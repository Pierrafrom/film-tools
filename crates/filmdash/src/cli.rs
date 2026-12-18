//! Command line and event loop (spec 004 R10–R12).

use std::collections::HashMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use clap::{Args, Parser, Subcommand};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event;

use crate::app::{Action, App};
use crate::library::Library;
use crate::media::{Ffprobe, MediaInfo, ProbeCache, Video, probe_all};
use crate::size_tree::{self, SortKey, TreeOptions};
use crate::subtitles::FetchSubsHistory;
use crate::ui;

const LIBRARY_ENV_VAR: &str = "ORGANIZE_FILMS_LIBRARY";
const FETCH_SUBS_ENV_VAR: &str = "FILMDASH_FETCH_SUBS";
const DEFAULT_FETCH_SUBS: &str = "fetch-subs";
const ORGANIZE_ENV_VAR: &str = "FILMDASH_ORGANIZE";
const DEFAULT_ORGANIZE: &str = "organize-films";
const NFO_ENV_VAR: &str = "FILMDASH_NFO";
const DEFAULT_NFO: &str = "filmnfo";
const CLAUDE_ENV_VAR: &str = "FILMDASH_CLAUDE";
const DEFAULT_CLAUDE: &str = "claude";
const CLAUDE_DIR_ENV_VAR: &str = "FILMDASH_CLAUDE_DIR";

const EXAMPLES: &str = "Examples:
  filmdash                          open the dashboard on $ORGANIZE_FILMS_LIBRARY
  filmdash D:\\Films --no-probe      skip ffprobe (sizes, nfo and Subs/ only)
  filmdash tree --depth 1           print the biggest entries, like show-films
  filmdash tree -d --sort date      folders only, newest first";

/// A terminal dashboard of the film library.
#[derive(Debug, Parser)]
#[command(version, about, after_help = EXAMPLES, args_conflicts_with_subcommands = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    dashboard: DashboardArgs,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the size tree of the library and a total.
    Tree(TreeArgs),
}

#[derive(Debug, Args)]
struct DashboardArgs {
    /// The film library [default: `$ORGANIZE_FILMS_LIBRARY`, else the current folder].
    library: Option<PathBuf>,
    /// Do not run ffprobe: no duration, resolution, codec or embedded tracks.
    #[arg(long)]
    no_probe: bool,
}

#[derive(Debug, Args)]
struct TreeArgs {
    /// The folder [default: `$ORGANIZE_FILMS_LIBRARY`, else the current folder].
    library: Option<PathBuf>,
    /// Levels shown [default: all].
    #[arg(short = 'L', long)]
    depth: Option<usize>,
    /// Order of siblings.
    #[arg(short, long, value_enum, default_value_t = SortKey::Size)]
    sort: SortKey,
    /// Hide files.
    #[arg(short = 'd', long)]
    folders_only: bool,
    /// Exact sizes in bytes.
    #[arg(short, long)]
    bytes: bool,
}

/// How the command ended, as a process exit code (R12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Success,
    Failure,
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        match outcome {
            Outcome::Success => Self::SUCCESS,
            Outcome::Failure => Self::from(2),
        }
    }
}

fn library_root(argument: Option<&Path>) -> Result<PathBuf> {
    let root = match argument {
        Some(path) => path.to_path_buf(),
        None => std::env::var_os(LIBRARY_ENV_VAR).map_or_else(|| PathBuf::from("."), PathBuf::from),
    };
    if !root.is_dir() {
        bail!("the library {} is not a folder", root.display());
    }
    Ok(std::path::absolute(&root)?)
}

fn data_dir(app: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(app)
}

/// Everything the dashboard shows, read from disk.
struct Snapshot {
    library: Library,
    media: HashMap<PathBuf, MediaInfo>,
    history: FetchSubsHistory,
}

fn load(root: &Path, should_probe: bool) -> Result<Snapshot> {
    let library = Library::scan(root).with_context(|| format!("cannot read {}", root.display()))?;
    let media = if should_probe {
        let videos: Vec<Video> = library
            .films
            .iter()
            .filter_map(|film| Video::at(film.video()?).ok())
            .collect();
        let cache_path = data_dir("filmdash").join("probe-cache.json");
        let mut cache = ProbeCache::load(&cache_path);
        let media = probe_all(&Ffprobe, &mut cache, &videos);
        // A cache that cannot be written only costs a slower next start.
        let _ = cache.save(&cache_path);
        media
    } else {
        HashMap::new()
    };
    let history = FetchSubsHistory::load(&data_dir("fetch-subs").join("state.json"));
    Ok(Snapshot {
        library,
        media,
        history,
    })
}

fn open_folder(path: &Path) -> String {
    match Process::new("explorer").arg(path).spawn() {
        Ok(_) => format!("opened {}", path.display()),
        Err(error) => format!("cannot open Explorer: {error}"),
    }
}

/// A program with its leading arguments, from an environment variable
/// holding a command line (split on whitespace: a program on `PATH` plus
/// simple flags, D4) or from a default.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CommandSpec {
    program: String,
    arguments: Vec<String>,
}

impl CommandSpec {
    fn parse(command_line: &str, default_program: &str) -> Self {
        let mut parts = command_line.split_whitespace().map(str::to_owned);
        Self {
            program: parts.next().unwrap_or_else(|| default_program.to_owned()),
            arguments: parts.collect(),
        }
    }

    fn from_env(variable: &str, default_program: &str) -> Self {
        Self::parse(
            &std::env::var(variable).unwrap_or_default(),
            default_program,
        )
    }

    fn with(mut self, extra: impl IntoIterator<Item = String>) -> Self {
        self.arguments.extend(extra);
        self
    }

    fn shown(&self) -> String {
        std::iter::once(self.program.as_str())
            .chain(self.arguments.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The prompt that starts Claude on the `/subs` skill for a failed search.
fn claude_prompt(film: &str) -> String {
    format!(
        "/subs The French subtitle search failed for \"{film}\". Explain why, and \
         try to fix it; ask me before running anything that changes files."
    )
}

/// Leave the alternate screen, run `job` in the plain console, then come
/// back whatever happened and drop keys typed meanwhile.
fn in_console(
    terminal: &mut DefaultTerminal,
    job: impl FnOnce() -> io::Result<std::process::ExitStatus>,
    describe: impl FnOnce(&io::Result<std::process::ExitStatus>) -> String,
) -> Result<String> {
    ratatui::restore();
    let status = job();
    *terminal = ratatui::try_init()?;
    terminal.clear()?;
    while event::poll(Duration::ZERO)? {
        let _ = event::read()?;
    }
    Ok(describe(&status))
}

/// Run `command` in the console (`directory` as working folder) and wait
/// for Enter so its output stays readable.
fn run_and_pause(
    command: &CommandSpec,
    directory: Option<&Path>,
) -> io::Result<std::process::ExitStatus> {
    writeln!(io::stdout(), "> {}\n", command.shown())?;
    let status = run_interactive(command, directory);
    writeln!(io::stdout(), "\nPress Enter to go back to filmdash.")?;
    io::stdin().read_line(&mut String::new())?;
    status
}

fn run_interactive(
    command: &CommandSpec,
    directory: Option<&Path>,
) -> io::Result<std::process::ExitStatus> {
    let mut process = Process::new(&command.program);
    process.args(&command.arguments);
    if let Some(directory) = directory {
        process.current_dir(directory);
    }
    process.status()
}

fn outcome(
    what: &str,
    variable: &str,
    command: &CommandSpec,
    status: &io::Result<std::process::ExitStatus>,
) -> String {
    match status {
        Ok(status) if status.success() => format!("{what} finished"),
        Ok(status) => format!("{what} failed ({status})"),
        Err(error) => format!(
            "cannot start `{}`: {error} (set ${variable})",
            command.program
        ),
    }
}

/// Run fetch-subs for `film` outside the alternate screen, so it can ask
/// for confirmation, then come back (D4).
fn fetch_subs(terminal: &mut DefaultTerminal, film: &str) -> Result<String> {
    let command = CommandSpec::from_env(FETCH_SUBS_ENV_VAR, DEFAULT_FETCH_SUBS)
        .with(["--film".to_owned(), film.to_owned()]);
    in_console(
        terminal,
        || run_and_pause(&command, None),
        |status| {
            outcome(
                &format!("fetch-subs for {film}"),
                FETCH_SUBS_ENV_VAR,
                &command,
                status,
            )
        },
    )
}

/// Run organize-films on the library: it previews the renames and asks
/// before applying (spec R13).
fn organize(terminal: &mut DefaultTerminal, root: &Path) -> Result<String> {
    let command = CommandSpec::from_env(ORGANIZE_ENV_VAR, DEFAULT_ORGANIZE)
        .with([root.display().to_string()]);
    in_console(
        terminal,
        || run_and_pause(&command, None),
        |status| outcome("organize-films", ORGANIZE_ENV_VAR, &command, status),
    )
}

/// Run filmnfo for `film`: it previews the file and asks before writing
/// (spec R15).
fn make_nfo(terminal: &mut DefaultTerminal, root: &Path, film: &str) -> Result<String> {
    let command = CommandSpec::from_env(NFO_ENV_VAR, DEFAULT_NFO).with([
        root.display().to_string(),
        "--film".to_owned(),
        film.to_owned(),
    ]);
    in_console(
        terminal,
        || run_and_pause(&command, None),
        |status| {
            outcome(
                &format!("filmnfo for {film}"),
                NFO_ENV_VAR,
                &command,
                status,
            )
        },
    )
}

/// Start Claude on the `/subs` skill for `film`; it takes over the console
/// until the user leaves it (spec R14).
fn ask_claude(terminal: &mut DefaultTerminal, film: &str) -> Result<String> {
    let command = CommandSpec::from_env(CLAUDE_ENV_VAR, DEFAULT_CLAUDE).with([claude_prompt(film)]);
    let directory = std::env::var_os(CLAUDE_DIR_ENV_VAR).map(PathBuf::from);
    in_console(
        terminal,
        || run_interactive(&command, directory.as_deref()),
        |status| outcome("Claude session", CLAUDE_ENV_VAR, &command, status),
    )
}

fn rescan(app: &mut App, root: &Path, should_probe: bool) -> String {
    match load(root, should_probe) {
        Ok(snapshot) => {
            app.replace(snapshot.library, snapshot.media, &snapshot.history);
            "library rescanned".to_owned()
        }
        Err(error) => format!("{error:#}"),
    }
}

fn event_loop(
    terminal: &mut DefaultTerminal,
    app: &mut App,
    root: &Path,
    should_probe: bool,
) -> Result<()> {
    loop {
        terminal.draw(|frame| ui::render(frame, &mut *app))?;
        let Some(key) = event::read()?.as_key_press_event() else {
            continue;
        };
        let message = match app.handle_key(key) {
            Action::None => continue,
            Action::Quit => return Ok(()),
            Action::Open(path) => open_folder(&path),
            Action::Rescan => rescan(app, root, should_probe),
            Action::FetchSubs(film) => {
                let result = fetch_subs(terminal, &film)?;
                format!("{result} · {}", rescan(app, root, should_probe))
            }
            Action::Organize => {
                let result = organize(terminal, root)?;
                format!("{result} · {}", rescan(app, root, should_probe))
            }
            Action::MakeNfo(film) => {
                let result = make_nfo(terminal, root, &film)?;
                format!("{result} · {}", rescan(app, root, should_probe))
            }
            Action::AskClaude(film) => {
                let result = ask_claude(terminal, &film)?;
                format!("{result} · {}", rescan(app, root, should_probe))
            }
        };
        app.message = Some(message);
    }
}

fn run_dashboard(args: &DashboardArgs) -> Result<Outcome> {
    let root = library_root(args.library.as_deref())?;
    let should_probe = !args.no_probe;
    if should_probe {
        writeln!(io::stderr(), "Reading {} …", root.display())?;
    }
    let snapshot = load(&root, should_probe)?;
    let mut app = App::new(snapshot.library, snapshot.media, &snapshot.history);
    if should_probe && !Ffprobe::is_available() {
        app.message =
            Some("ffprobe not found on PATH: lengths, codecs and tracks unknown".to_owned());
    }
    ratatui::run(|terminal| event_loop(terminal, &mut app, &root, should_probe))?;
    Ok(Outcome::Success)
}

fn run_tree(args: &TreeArgs) -> Result<Outcome> {
    let root = library_root(args.library.as_deref())?;
    let tree = size_tree::scan(&root)?;
    let options = TreeOptions {
        depth: args.depth,
        sort: args.sort,
        is_folders_only: args.folders_only,
    };
    io::stdout()
        .lock()
        .write_all(size_tree::render(&tree, options, args.bytes).as_bytes())?;
    Ok(Outcome::Success)
}

/// Run `filmdash` with the process arguments; return its exit code.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let result = match &cli.command {
        Some(Command::Tree(args)) => run_tree(args),
        None => run_dashboard(&cli.dashboard),
    };
    match result {
        Ok(outcome) => outcome.into(),
        Err(error) => {
            let _ = writeln!(io::stderr(), "error: {error:#}");
            Outcome::Failure.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_command_line_and_appends_arguments() {
        let command = CommandSpec::parse("uv run --project X fetch-subs", "fetch-subs")
            .with(["--film".to_owned(), "Mandy (2018)".to_owned()]);
        assert_eq!(command.program, "uv");
        assert_eq!(
            command.arguments,
            [
                "run",
                "--project",
                "X",
                "fetch-subs",
                "--film",
                "Mandy (2018)"
            ]
        );
        assert_eq!(
            command.shown(),
            "uv run --project X fetch-subs --film Mandy (2018)"
        );
    }

    #[test]
    fn an_empty_command_line_uses_the_default_program() {
        assert_eq!(CommandSpec::parse("  ", "claude").program, "claude");
        assert_eq!(
            CommandSpec::parse("", "claude").arguments,
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_claude_prompt_starts_the_subs_skill_for_the_film() {
        let prompt = claude_prompt("The Raid (2011)");
        assert!(prompt.starts_with("/subs "));
        assert!(prompt.contains("\"The Raid (2011)\""));
    }

    #[test]
    fn reports_how_a_console_command_ended() {
        let command = CommandSpec::parse("nope", "nope");
        let missing = Err(io::Error::from(io::ErrorKind::NotFound));
        let text = outcome("organize-films", "FILMDASH_ORGANIZE", &command, &missing);
        assert!(text.starts_with("cannot start `nope`"));
        assert!(text.contains("$FILMDASH_ORGANIZE"));
    }
}
