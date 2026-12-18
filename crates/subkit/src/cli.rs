//! The `subkit` command line: argument parsing, the pipeline of each
//! command, report printing and exit codes.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use clap::{ArgGroup, Args, Parser, Subcommand};

use crate::check::{Report, Severity, check};
use crate::decode::decode;
use crate::output::{self, Destination, Input};
use crate::repair::repair;
use crate::split::split_cues;
use crate::srt;
use crate::timestamp::{Offset, Timestamp};
use crate::timing::{LinearMap, NegativeTimes, shift, stretch};

/// How a command ended, mapped to the process exit code (spec R14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    /// Exit 0.
    Success,
    /// Exit 1: `check` found errors (or warnings with `--strict`).
    Findings,
    /// Exit 2: unreadable input or usage error.
    Failure,
}

impl From<Outcome> for ExitCode {
    fn from(outcome: Outcome) -> Self {
        Self::from(match outcome {
            Outcome::Success => 0,
            Outcome::Findings => 1,
            Outcome::Failure => 2,
        })
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "subkit",
    version,
    about = "Check and fix SRT subtitles.",
    long_about = "Check and fix SRT subtitles: encoding repair, dialogue split, lint, shift and \
                  stretch. Fixing commands write UTF-8 SRT to stdout, to -o FILE, or over the \
                  input with --in-place (a .subkit-backup copy is kept). `-` reads stdin.",
    after_help = "Examples:\n  subkit check \"Film (2001).fr.srt\"\n  subkit repair film.srt --in-place\n  \
                  subkit repair film.srt | subkit split - -o film.fixed.srt"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Report reading-speed, line, timing and character problems.
    #[command(
        after_help = "Examples:\n  subkit check film.srt\n  subkit check *.srt --json\n\n\
                            Exit code: 0 no error, 1 errors (or warnings with --strict), 2 unreadable file."
    )]
    Check(CheckArgs),
    /// Fix damaged characters (`c ur` for `cœur`, `æ` for `œ`, stray carriage returns).
    #[command(after_help = "Example:\n  subkit repair film.srt --in-place")]
    Repair(FixArgs),
    /// Give each speaker of a dialogue cue its own cue.
    #[command(after_help = "Example:\n  subkit split film.srt -o film.split.srt")]
    Split(FixArgs),
    /// Move every cue (or every cue from a time) by a constant offset.
    #[command(
        after_help = "Examples:\n  subkit shift film.srt --by +1.5s --in-place\n  \
                            subkit shift film.srt --by -200ms --from 00:42:10,000"
    )]
    Shift(ShiftArgs),
    /// Rescale times for another framerate, or through two sync points.
    #[command(
        after_help = "Examples:\n  subkit stretch film.srt --fps 25:23.976\n  \
                            subkit stretch film.srt --map 00:01:00,000=00:01:02,000 --map 01:30:00,000=01:30:05,500"
    )]
    Stretch(StretchArgs),
}

#[derive(Debug, Args)]
struct CheckArgs {
    /// Subtitle files (`-` for stdin).
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Print one JSON document (an array with one report per file).
    #[arg(long)]
    json: bool,
    /// Exit 1 on warnings too.
    #[arg(long)]
    strict: bool,
}

#[derive(Debug, Args)]
struct OutputArgs {
    /// Subtitle file (`-` for stdin).
    file: PathBuf,
    /// Write to this file instead of stdout.
    #[arg(short, long, conflicts_with = "in_place")]
    output: Option<PathBuf>,
    /// Replace the input file, keeping `<file>.subkit-backup`.
    #[arg(long)]
    in_place: bool,
}

impl OutputArgs {
    fn input(&self) -> Input {
        Input::from_argument(&self.file)
    }

    fn destination(&self) -> Destination {
        match (&self.output, self.in_place) {
            (Some(path), _) => Destination::File(path.clone()),
            (None, true) => Destination::InPlace,
            (None, false) => Destination::Stdout,
        }
    }
}

#[derive(Debug, Args)]
struct FixArgs {
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, Args)]
struct ShiftArgs {
    #[command(flatten)]
    output: OutputArgs,
    /// Offset: `+1.5s`, `-200ms` or `-00:00:01,500`.
    #[arg(long, allow_hyphen_values = true)]
    by: Offset,
    /// Only move cues starting at or after this time.
    #[arg(long, default_value = "00:00:00,000")]
    from: Timestamp,
    /// Cut times that would become negative at zero instead of failing.
    #[arg(long)]
    clamp: bool,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("mapping").required(true).args(["fps", "map"])))]
struct StretchArgs {
    #[command(flatten)]
    output: OutputArgs,
    /// Framerate conversion `FROM:TO`, such as `25:23.976`.
    #[arg(long, value_parser = parse_framerates)]
    fps: Option<(f64, f64)>,
    /// A sync point `SOURCE=TARGET`; give exactly two.
    #[arg(long, value_parser = parse_sync_point)]
    map: Vec<(Timestamp, Timestamp)>,
    /// Cut times that would become negative at zero instead of failing.
    #[arg(long)]
    clamp: bool,
}

fn parse_framerates(text: &str) -> Result<(f64, f64), String> {
    let (from, to) = text
        .split_once(':')
        .ok_or("expected FROM:TO, such as 25:23.976")?;
    let rate = |value: &str| {
        value
            .trim()
            .parse::<f64>()
            .map_err(|error| format!("`{value}`: {error}"))
    };
    Ok((rate(from)?, rate(to)?))
}

fn parse_sync_point(text: &str) -> Result<(Timestamp, Timestamp), String> {
    let (source, target) = text.split_once('=').ok_or("expected SOURCE=TARGET")?;
    let time = |value: &str| {
        value
            .parse::<Timestamp>()
            .map_err(|error| error.to_string())
    };
    Ok((time(source)?, time(target)?))
}

const fn negative_times(clamp: bool) -> NegativeTimes {
    if clamp {
        NegativeTimes::Clamp
    } else {
        NegativeTimes::Reject
    }
}

/// Read, transform and write one subtitle; `transform` gets the decoded text.
fn fix(args: &OutputArgs, transform: impl FnOnce(&str) -> Result<String>) -> Result<()> {
    let input = args.input();
    let destination = args.destination();
    // `output::write` refuses this too, but only after stdin was read: fail first.
    if destination == Destination::InPlace && input == Input::Stdin {
        bail!(output::OutputError::InPlaceStdin);
    }
    let bytes = input.read()?;
    let content = transform(&decode(&bytes).text)?;
    output::write(&destination, &input, &content)?;
    Ok(())
}

/// Parse cues for a fixing command; blank cues are dropped silently
/// (`check` is the command that reports them).
fn parse_cues(text: &str) -> Result<Vec<crate::cue::Cue>> {
    Ok(srt::parse(text)?.cues)
}

fn run_repair(args: &FixArgs) -> Result<()> {
    fix(&args.output, |text| {
        let (repaired, stats) = repair(text);
        eprintln!(
            "subkit: repaired {} control characters, {} æ→œ, {} stray carriage returns",
            stats.control_characters, stats.ae_for_oe, stats.stray_carriage_returns
        );
        Ok(srt::write(&parse_cues(&repaired)?))
    })
}

fn run_split(args: &FixArgs) -> Result<()> {
    fix(&args.output, |text| {
        Ok(srt::write(&split_cues(&parse_cues(text)?)))
    })
}

fn run_shift(args: &ShiftArgs) -> Result<()> {
    fix(&args.output, |text| {
        let cues = shift(
            &parse_cues(text)?,
            args.by,
            args.from,
            negative_times(args.clamp),
        )?;
        Ok(srt::write(&cues))
    })
}

fn run_stretch(args: &StretchArgs) -> Result<()> {
    let map = match (args.fps, args.map.as_slice()) {
        (Some((from, to)), _) => LinearMap::from_fps(from, to)?,
        (None, [first, second]) => LinearMap::through(*first, *second)?,
        (None, _) => bail!("--map needs exactly two sync points"),
    };
    fix(&args.output, |text| {
        Ok(srt::write(&stretch(
            &parse_cues(text)?,
            map,
            negative_times(args.clamp),
        )?))
    })
}

fn check_file(argument: &Path) -> Result<Report> {
    let input = Input::from_argument(argument);
    let decoded = decode(&input.read()?);
    let parsed = srt::parse(&decoded.text)?;
    Ok(check(&input.display_name(), &decoded, &parsed))
}

fn print_report(out: &mut impl Write, report: &Report) -> io::Result<()> {
    writeln!(
        out,
        "{} ({}, {} cues)",
        report.file, report.encoding, report.cues
    )?;
    for finding in &report.findings {
        let place = match (&finding.cue, &finding.start) {
            (Some(cue), Some(start)) => format!("#{cue} {start}"),
            _ => "file".to_owned(),
        };
        writeln!(
            out,
            "  {place:<20} {:<8} {:<22} {}",
            finding.severity,
            finding.rule.id(),
            finding.message
        )?;
    }
    writeln!(
        out,
        "  {} errors, {} warnings, {} infos",
        report.count(Severity::Error),
        report.count(Severity::Warning),
        report.count(Severity::Info)
    )
}

/// Run `check` on every file.
fn run_check(args: &CheckArgs) -> Result<Outcome> {
    let stdin_count = args
        .files
        .iter()
        .filter(|file| Input::from_argument(file) == Input::Stdin)
        .count();
    if stdin_count > 1 {
        bail!("`-` (stdin) can be given only once");
    }
    let mut reports = Vec::new();
    let mut outcome = Outcome::Success;
    for argument in &args.files {
        match check_file(argument) {
            Ok(report) => reports.push(report),
            Err(error) => {
                eprintln!(
                    "subkit: {}: {error:#}",
                    Input::from_argument(argument).display_name()
                );
                outcome = Outcome::Failure;
            }
        }
    }
    let mut out = io::stdout().lock();
    if args.json {
        serde_json::to_writer_pretty(&mut out, &reports)?;
        writeln!(out)?;
    } else {
        for report in &reports {
            print_report(&mut out, report)?;
        }
    }
    let threshold = if args.strict {
        Severity::Warning
    } else {
        Severity::Error
    };
    let has_findings = reports
        .iter()
        .flat_map(|report| &report.findings)
        .any(|finding| finding.severity >= threshold);
    if has_findings {
        outcome = outcome.max(Outcome::Findings);
    }
    Ok(outcome)
}

impl Command {
    /// Return the input file of a fixing command (`check` names its files
    /// in its own messages).
    fn file(&self) -> Option<&Path> {
        match self {
            Self::Check(_) => None,
            Self::Repair(args) | Self::Split(args) => Some(&args.output.file),
            Self::Shift(args) => Some(&args.output.file),
            Self::Stretch(args) => Some(&args.output.file),
        }
    }
}

/// Parse the command line, run the command, and return the process exit
/// code: 0 success, 1 findings (`check` only), 2 usage or input error.
pub fn run() -> ExitCode {
    let cli = Cli::parse();
    let success = |()| Outcome::Success;
    let result = match &cli.command {
        Command::Check(args) => run_check(args),
        Command::Repair(args) => run_repair(args).map(success),
        Command::Split(args) => run_split(args).map(success),
        Command::Shift(args) => run_shift(args).map(success),
        Command::Stretch(args) => run_stretch(args).map(success),
    };
    let result = match cli.command.file() {
        Some(file) => result.with_context(|| Input::from_argument(file).display_name()),
        None => result,
    };
    match result {
        Ok(outcome) => outcome.into(),
        Err(error) => {
            eprintln!("subkit: {error:#}");
            Outcome::Failure.into()
        }
    }
}
