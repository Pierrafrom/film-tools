//! Command-line interface (spec 003 R12–R15).

use std::io::{self, Write as _};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use clap::{Args, Parser, Subcommand};

use crate::logging::{self, Console};
use crate::notifier::{Notifier, ToastNotifier};
use crate::paths::{self, InstanceLock};
use crate::probe::FileLockProbe;
use crate::runner::ProcessOrganizer;
use crate::service::Service;
use crate::tracker::Tracker;
use crate::{autostart, watcher};

const LIBRARY_ENV_VAR: &str = "ORGANIZE_FILMS_LIBRARY";
const SERVICE_EXE: &str = "film-watch-service.exe";
const TICK: Duration = Duration::from_secs(1);
const STATUS_LOG_LINES: usize = 5;

const EXAMPLES: &str = "Examples:
  film-watch run                       watch $ORGANIZE_FILMS_LIBRARY in this window
  film-watch run --quiet-period 30s --dry-run
  film-watch once                      organize what is pending now, then exit
  film-watch install                   start the watcher at every logon (and now)
  film-watch status
  film-watch uninstall";

/// Watch the film library and run organize-films on new downloads.
#[derive(Debug, Parser)]
#[command(version, about, after_help = EXAMPLES)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Watch in the foreground until stopped (Ctrl+C).
    Run(RunArgs),
    /// Organize the pending entries present now, then exit.
    Once(OrganizeArgs),
    /// Start the watcher at every logon with these options, and now.
    Install(RunArgs),
    /// Remove the logon entry and stop the background watcher.
    Uninstall,
    /// Show the logon entry, whether a watcher runs, and the last log lines.
    Status,
}

/// Options shared by every command that runs organize-films.
#[derive(Debug, Clone, Args)]
struct OrganizeArgs {
    /// The film library [default: `$ORGANIZE_FILMS_LIBRARY`].
    #[arg(long)]
    library: Option<PathBuf>,
    /// The organize command; `--yes <library>` is appended.
    #[arg(long, default_value = "organize-films")]
    command: String,
    /// Log and notify what would run, without running it.
    #[arg(long)]
    dry_run: bool,
    /// Log only: show no Windows notification.
    #[arg(long)]
    no_notify: bool,
}

/// The notifier chosen on the command line.
#[derive(Debug, Clone, Copy)]
enum CliNotifier {
    Toast,
    Silent,
}

impl Notifier for CliNotifier {
    fn notify(&self, title: &str, body: &str) {
        match self {
            Self::Toast => ToastNotifier.notify(title, body),
            Self::Silent => {}
        }
    }
}

/// Options of a watcher (`run`, `install`, and the background service).
#[derive(Debug, Clone, Parser)]
#[command(
    name = "film-watch-service",
    version,
    about = "The windowless film-watch watcher"
)]
pub struct RunArgs {
    #[command(flatten)]
    organize: OrganizeArgs,
    /// How long an entry must stay unchanged before it is organized
    /// (`90s`, `2m`, `500ms`).
    #[arg(long, default_value = "2m", value_parser = parse_duration)]
    quiet_period: Duration,
}

/// How a command ended, as a process exit code (R15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Success,
    OrganizeFailed,
    Failure,
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Success => Self::SUCCESS,
            Outcome::OrganizeFailed => Self::from(1),
            Outcome::Failure => Self::from(2),
        }
    }
}

/// Parse a duration such as `500ms`, `90s`, `2m` or `1h`.
fn parse_duration(text: &str) -> Result<Duration, String> {
    let split = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    let value: u64 = digits
        .parse()
        .map_err(|_| format!("`{text}` does not start with a number"))?;
    let duration = match unit {
        "ms" => Duration::from_millis(value),
        "s" => Duration::from_secs(value),
        "m" => Duration::from_secs(value.saturating_mul(60)),
        "h" => Duration::from_secs(value.saturating_mul(3_600)),
        _ => return Err(format!("`{text}`: use ms, s, m or h")),
    };
    if duration.is_zero() {
        return Err("the quiet period must be longer than zero".to_owned());
    }
    Ok(duration)
}

/// Find a program the way the shell would: a path as is, a bare name on
/// `PATH` with the `PATHEXT` extensions.
fn find_program(program: &str) -> Option<PathBuf> {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let extensions = std::env::var("PATHEXT").unwrap_or_default();
    let suffixes: Vec<&str> = std::iter::once("").chain(extensions.split(';')).collect();
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|folder| {
        suffixes
            .iter()
            .map(|suffix| folder.join(format!("{program}{suffix}")))
            .find(|path| path.is_file())
    })
}

impl OrganizeArgs {
    const fn notifier(&self) -> CliNotifier {
        if self.no_notify {
            CliNotifier::Silent
        } else {
            CliNotifier::Toast
        }
    }

    fn library(&self) -> Result<PathBuf> {
        let library = match &self.library {
            Some(path) => path.clone(),
            None => std::env::var_os(LIBRARY_ENV_VAR)
                .map(PathBuf::from)
                .with_context(|| format!("no --library and ${LIBRARY_ENV_VAR} is not set"))?,
        };
        if !library.is_dir() {
            bail!("the library {} is not a folder", library.display());
        }
        Ok(std::path::absolute(&library)?)
    }

    /// Resolve the library and check the command exists (R15).
    fn organizer(&self) -> Result<(PathBuf, ProcessOrganizer)> {
        let library = self.library()?;
        let organizer = ProcessOrganizer::new(&self.command, &library)?;
        let program = crate::runner::split_command(&self.command).swap_remove(0);
        if find_program(&program).is_none() {
            bail!("`{program}` was not found on PATH");
        }
        Ok((library, organizer))
    }
}

/// How long a starting watcher waits for an old one (just killed by
/// `install`) to release the lock.
const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_RETRY: Duration = Duration::from_millis(250);

fn acquire_lock(wait: Duration) -> Result<InstanceLock> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        if let Some(lock) = InstanceLock::acquire(&paths::data_dir())? {
            return Ok(lock);
        }
        if std::time::Instant::now() >= deadline {
            bail!("a film-watch watcher is already running (see `film-watch status`)");
        }
        std::thread::sleep(LOCK_RETRY);
    }
}

fn run_watch(args: &RunArgs, lock_wait: Duration) -> Result<Outcome> {
    let _lock = acquire_lock(lock_wait)?;
    let (library, organizer) = args.organize.organizer()?;
    tracing::info!(command = %organizer.describe(), "film-watch started");
    let mut service = Service::new(
        &library,
        Tracker::new(args.quiet_period),
        FileLockProbe,
        organizer,
        args.organize.notifier(),
    );
    if args.organize.dry_run {
        service = service.dry_run();
    }
    watcher::watch(&mut service, &library, TICK, |_| ControlFlow::Continue(()))?;
    Ok(Outcome::Success)
}

/// No instance lock: `once` is meant to work next to the background
/// watcher (spec 003 D6).
fn run_once(args: &OrganizeArgs) -> Result<Outcome> {
    let (library, organizer) = args.organizer()?;
    let mut service = Service::new(
        &library,
        Tracker::new(Duration::ZERO),
        FileLockProbe,
        organizer,
        args.notifier(),
    );
    if args.dry_run {
        service = service.dry_run();
    }
    let Some(report) = service.run_now()? else {
        tracing::info!("nothing pending");
        return Ok(Outcome::Success);
    };
    Ok(if report.is_success() {
        Outcome::Success
    } else {
        Outcome::OrganizeFailed
    })
}

/// The service's arguments for the logon entry (absolute library path).
fn service_arguments(args: &RunArgs, library: &Path) -> Result<Vec<String>> {
    if args.organize.command.contains('"') {
        bail!("install cannot store a --command with quotes; put the program on PATH instead");
    }
    let mut arguments = vec![
        "--library".to_owned(),
        // A trailing separator would escape the closing quote of the value.
        library
            .display()
            .to_string()
            .trim_end_matches(['\\', '/'])
            .to_owned(),
        "--quiet-period".to_owned(),
        format!("{}ms", args.quiet_period.as_millis()),
        "--command".to_owned(),
        args.organize.command.clone(),
    ];
    if args.organize.dry_run {
        arguments.push("--dry-run".to_owned());
    }
    if args.organize.no_notify {
        arguments.push("--no-notify".to_owned());
    }
    Ok(arguments)
}

fn stop_background_watcher() {
    // The watcher has no window to close: end it by image name.
    let _ = Process::new("taskkill")
        .args(["/IM", SERVICE_EXE, "/F"])
        .output();
}

/// Start the background watcher so it outlives this process and holds
/// none of its handles: `Command::spawn` lets the child inherit every
/// inheritable handle (a terminal pipe would then never close), while
/// `Start-Process` goes through `ShellExecute`, which inherits nothing.
fn start_detached(service: &Path, arguments: &[String]) -> Result<()> {
    let literal = |text: &str| format!("'{}'", text.replace('\'', "''"));
    let script = format!(
        "Start-Process -FilePath {} -ArgumentList {}",
        literal(&service.display().to_string()),
        literal(&autostart::join_arguments(arguments))
    );
    let status = Process::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        bail!("cannot start {}", service.display());
    }
    Ok(())
}

fn run_install(args: &RunArgs) -> Result<Outcome> {
    let (library, _) = args.organize.organizer()?;
    let service = std::env::current_exe()?
        .parent()
        .context("cannot locate the film-watch folder")?
        .join(SERVICE_EXE);
    if !service.is_file() {
        bail!("{} is missing next to film-watch", service.display());
    }
    let arguments = service_arguments(args, &library)?;
    let command = autostart::command_line(&service.display().to_string(), &arguments);
    autostart::install(&command)?;
    stop_background_watcher();
    start_detached(&service, &arguments)?;
    tracing::info!(%command, "installed and started");
    Ok(Outcome::Success)
}

fn run_uninstall() -> Result<Outcome> {
    let was_installed = autostart::uninstall()?;
    stop_background_watcher();
    tracing::info!(was_installed, "uninstalled");
    Ok(Outcome::Success)
}

fn run_status() -> Result<Outcome> {
    let data = paths::data_dir();
    let mut out = io::stdout().lock();
    match autostart::query()? {
        Some(command) => writeln!(out, "logon entry: {command}")?,
        None => writeln!(out, "logon entry: not installed")?,
    }
    let is_running = InstanceLock::acquire(&data)?.is_none();
    writeln!(
        out,
        "watcher running: {}",
        if is_running { "yes" } else { "no" }
    )?;
    let log = paths::log_file(&data);
    writeln!(out, "log: {}", log.display())?;
    for line in logging::last_lines(&log, STATUS_LOG_LINES).unwrap_or_default() {
        writeln!(out, "  {line}")?;
    }
    Ok(Outcome::Success)
}

fn finish(result: Result<Outcome>) -> ExitCode {
    match result {
        Ok(outcome) => outcome.into(),
        // The reader of `status` closed the pipe early (`| head`): not a failure.
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|io_error| io_error.kind() == io::ErrorKind::BrokenPipe) =>
        {
            Outcome::Success.into()
        }
        Err(error) => {
            tracing::error!(error = format!("{error:#}"), "film-watch stopped");
            Outcome::Failure.into()
        }
    }
}

fn start_logging(console: Console) -> Result<()> {
    logging::init(&paths::log_file(&paths::data_dir()), console).context("cannot open the log file")
}

/// Run `film-watch` with the process arguments; return its exit code.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    if let Err(error) = start_logging(Console::Mirror) {
        let _ = writeln!(io::stderr(), "error: {error:#}");
        return Outcome::Failure.into();
    }
    finish(match &cli.command {
        Command::Run(args) => run_watch(args, Duration::ZERO),
        Command::Once(args) => run_once(args),
        Command::Install(args) => run_install(args),
        Command::Uninstall => run_uninstall(),
        Command::Status => run_status(),
    })
}

/// Run the windowless watcher: `run` with file-only logs, and a
/// notification when it stops on an error (nobody sees its console).
pub fn run_service() -> ExitCode {
    let args = RunArgs::parse();
    if start_logging(Console::Silent).is_err() {
        return Outcome::Failure.into();
    }
    let result = run_watch(&args, LOCK_WAIT);
    if let Err(error) = &result {
        ToastNotifier.notify("film-watch stopped", &format!("{error:#}"));
    }
    finish(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations() {
        assert_eq!(parse_duration("500ms"), Ok(Duration::from_millis(500)));
        assert_eq!(parse_duration("90s"), Ok(Duration::from_secs(90)));
        assert_eq!(parse_duration("2m"), Ok(Duration::from_secs(120)));
        assert_eq!(parse_duration("1h"), Ok(Duration::from_secs(3_600)));
        assert!(parse_duration("2").is_err());
        assert!(parse_duration("m").is_err());
        assert!(parse_duration("0s").is_err());
    }

    #[test]
    fn builds_the_service_arguments() {
        let args = RunArgs::parse_from(["x", "--quiet-period", "90s", "--dry-run"]);
        assert_eq!(
            service_arguments(&args, Path::new(r"C:\Films")).unwrap(),
            [
                "--library",
                r"C:\Films",
                "--quiet-period",
                "90000ms",
                "--command",
                "organize-films",
                "--dry-run"
            ]
        );
        let quoted = RunArgs::parse_from(["x", "--command", r#""C:\a b\x.exe""#]);
        assert!(service_arguments(&quoted, Path::new("C:/Films")).is_err());
    }

    #[test]
    fn finds_programs_on_path_and_by_path() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("tool.exe");
        std::fs::write(&program, b"").unwrap();
        assert_eq!(find_program(&program.display().to_string()), Some(program));
        assert!(find_program("film-watch-no-such-program").is_none());
    }

    #[test]
    fn exit_codes_follow_the_spec() {
        assert_eq!(ExitCode::from(Outcome::Success), ExitCode::SUCCESS);
        assert_eq!(ExitCode::from(Outcome::OrganizeFailed), ExitCode::from(1));
        assert_eq!(ExitCode::from(Outcome::Failure), ExitCode::from(2));
    }

    #[test]
    fn the_library_must_exist() {
        let args = OrganizeArgs {
            library: Some(PathBuf::from("Z:/no/such/library")),
            command: "x".into(),
            dry_run: false,
            no_notify: false,
        };
        assert!(args.library().is_err());
    }
}
