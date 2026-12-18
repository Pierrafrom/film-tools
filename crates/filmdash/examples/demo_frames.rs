//! Render the dashboard on a made-up library, one frame per key press, and
//! print the frames as JSON lines for `docs/demo/render.py`.
//!
//! Nothing here touches a real library: the films are empty files sized with
//! `set_len`, the probe data is written by hand.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use anyhow::Result;
use filmdash::app::{Action, App};
use filmdash::library::Library;
use filmdash::media::MediaInfo;
use filmdash::subtitles::FetchSubsHistory;
use filmdash::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use serde_json::json;

const WIDTH: u16 = 132;
const HEIGHT: u16 = 22;
const GIB: u64 = 1 << 30;

/// Title, year, size in GiB, minutes, audio, embedded subtitles, `.fr.srt`, nfo.
type FilmSpec = (
    &'static str,
    u16,
    u64,
    u64,
    &'static str,
    &'static [&'static str],
    bool,
    bool,
);

const FILMS: [FilmSpec; 8] = [
    ("Le Doulos", 1962, 4, 108, "fre", &[], false, true),
    ("Mandy", 2018, 7, 121, "eng", &["fre"], false, true),
    ("The Raid", 2011, 6, 101, "ind", &[], false, false),
    ("Parasite", 2019, 12, 132, "kor", &[], true, true),
    ("Fantastic Planet", 1973, 3, 71, "fre", &[], false, true),
    ("Drive", 2011, 9, 100, "eng", &[], false, true),
    ("Whiplash", 2014, 8, 106, "eng", &[], false, true),
    ("Stalker", 1979, 11, 162, "rus", &["fre"], false, true),
];

fn touch(path: &Path, size: u64) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    File::create(path)?.set_len(size)
}

fn build_library(root: &Path) -> Result<(Library, HashMap<std::path::PathBuf, MediaInfo>)> {
    let mut media = HashMap::new();
    for (title, year, gib, minutes, audio, subs, has_srt, has_nfo) in FILMS {
        let folder = root.join(format!("{title} ({year})"));
        let video = folder.join(format!("{title} ({year}).mkv"));
        touch(&video, gib * GIB)?;
        if has_nfo {
            touch(&folder.join(format!("{title} ({year}).nfo")), 600)?;
        }
        if has_srt {
            touch(
                &folder.join("Subs").join(format!("{title} ({year}).fr.srt")),
                90_000,
            )?;
        }
        media.insert(
            video,
            MediaInfo {
                duration_seconds: Some(minutes * 60),
                width: Some(1920),
                height: Some(800),
                video_codec: Some("h264".to_owned()),
                audio_languages: vec![audio.to_owned()],
                subtitle_languages: subs.iter().map(|tag| (*tag).to_owned()).collect(),
            },
        );
    }
    touch(&root.join("Nouveau.Film.2024.1080p.WEB.mkv"), 2 * GIB)?;
    Ok((Library::scan(root)?, media))
}

fn history(state: &Path) -> Result<FetchSubsHistory> {
    let record = json!({"films": {"Whiplash (2014)": {
        "attempts": [{"outcome": "rejected", "reason": "sync-failed"}]}}});
    fs::write(state, record.to_string())?;
    Ok(FetchSubsHistory::load(state))
}

fn frame(app: &App, hold_ms: u32, out: &mut impl Write) -> Result<()> {
    let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT))?;
    let mut app = app.clone();
    terminal.draw(|frame| ui::render(frame, &mut app))?;
    let rows: Vec<Vec<serde_json::Value>> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(usize::from(WIDTH))
        .map(|line| {
            line.iter()
                .map(|cell| {
                    json!([
                        cell.symbol(),
                        cell.fg.to_string(),
                        cell.bg.to_string(),
                        cell.modifier.bits()
                    ])
                })
                .collect()
        })
        .collect();
    writeln!(out, "{}", json!({"hold_ms": hold_ms, "rows": rows}))?;
    Ok(())
}

/// One step of the script: keys to press, then how long to hold the result.
enum Step {
    Keys(&'static str, u32),
    Code(KeyCode, u32),
}

fn press(app: &mut App, code: KeyCode) {
    if let Action::AskClaude(film) = app.handle_key(KeyEvent::from(code)) {
        app.message = Some(format!(
            "Claude session finished for {film} · library rescanned"
        ));
    }
}

fn main() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("Films");
    let (library, media) = build_library(&root)?;
    let history = history(&dir.path().join("state.json"))?;
    let mut app = App::new(library, media, &history);
    let mut out = io::stdout().lock();
    frame(&app, 1800, &mut out)?;
    let script = [
        Step::Code(KeyCode::Down, 250),
        Step::Code(KeyCode::Down, 250),
        Step::Keys("s", 900),
        Step::Keys("s", 1200),
        Step::Keys("f", 1500),
        Step::Keys("f", 1500),
        Step::Keys("f", 1200),
        Step::Keys("f", 800),
        Step::Keys("/", 500),
        Step::Keys("dri", 350),
        Step::Code(KeyCode::Enter, 1500),
        Step::Code(KeyCode::Esc, 0),
        Step::Keys("t", 2200),
        Step::Keys("s", 1500),
        Step::Keys("t", 1000),
        Step::Code(KeyCode::Down, 250),
        Step::Code(KeyCode::Down, 250),
        Step::Keys("c", 2800),
    ];
    for step in script {
        match step {
            Step::Code(KeyCode::Esc, _) => {
                // Esc leaves the search, then the dashboard would quit: clear
                // the search the way a user does, with a new `/` and Esc.
                press(&mut app, KeyCode::Char('/'));
                press(&mut app, KeyCode::Esc);
                frame(&app, 900, &mut out)?;
            }
            Step::Code(code, hold) => {
                press(&mut app, code);
                frame(&app, hold, &mut out)?;
            }
            Step::Keys(keys, hold) => {
                let count = keys.chars().count();
                for (index, key) in keys.chars().enumerate() {
                    press(&mut app, KeyCode::Char(key));
                    frame(&app, if index + 1 == count { hold } else { 250 }, &mut out)?;
                }
            }
        }
    }
    Ok(())
}
