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

/// Run fetch-subs for `film` outside the alternate screen, so it can ask
/// for confirmation, then come back (D4).
/// Run `command_line --film <film>` in the plain console and wait for Enter.
/// The command is split on whitespace: a program on `PATH` plus simple
/// flags (D4).
fn run_in_console(command_line: &str, film: &str) -> io::Result<std::process::ExitStatus> {
    let mut parts = command_line.split_whitespace();
    let program = parts.next().unwrap_or(DEFAULT_FETCH_SUBS);
    writeln!(io::stdout(), "> {command_line} --film \"{film}\"\n")?;
    let status = Process::new(program)
        .args(parts)
        .args(["--film", film])
        .status();
    writeln!(io::stdout(), "\nPress Enter to go back to filmdash.")?;
    io::stdin().read_line(&mut String::new())?;
    status
}

fn fetch_subs(terminal: &mut DefaultTerminal, film: &str) -> Result<String> {
    let command_line =
        std::env::var(FETCH_SUBS_ENV_VAR).unwrap_or_else(|_| DEFAULT_FETCH_SUBS.to_owned());
    ratatui::restore();
    let status = run_in_console(&command_line, film);
    // Come back to the dashboard whatever happened in the console.
    *terminal = ratatui::try_init()?;
    terminal.clear()?;
    // Keys typed while fetch-subs ran must not act on the dashboard.
    while event::poll(Duration::ZERO)? {
        let _ = event::read()?;
    }
    let program = command_line
        .split_whitespace()
        .next()
        .unwrap_or(DEFAULT_FETCH_SUBS);
    Ok(match status {
        Ok(status) if status.success() => format!("fetch-subs finished for {film}"),
        Ok(status) => format!("fetch-subs failed for {film} ({status})"),
        Err(error) => format!("cannot start `{program}`: {error} (set ${FETCH_SUBS_ENV_VAR})"),
    })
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
