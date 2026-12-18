//! Rendering (spec 004 R2, R8, R9): the film table or the size tree, and a
//! footer with totals and key help.

use std::fmt::Write as _;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize as _};
use ratatui::text::Line;
use ratatui::widgets::{Cell, Row, Table};

use crate::app::{App, Mode, RowRef};
use crate::library::Flag;
use crate::size_tree::{self, display_name, format_date, format_size};
use crate::subtitles::SubtitleState;

const HEADER: [&str; 9] = [
    "Title", "Year", "Size", "Length", "Res", "Codec", "FR subs", "Changed", "Flags",
];
/// Columns kept when the terminal is narrow, by index into [`HEADER`].
const NARROW_COLUMNS: [usize; 5] = [0, 1, 2, 6, 8];
const NARROW_WIDTH: u16 = 110;
const TABLE_KEYS: &str = "s sort  r reverse  f filter  / search  t tree  o open  g fetch-subs  n nfo  c ask Claude  O organize  R rescan  q quit";
const TREE_KEYS: &str =
    "s sort  +/- depth  * all  d folders  t table  O organize  R rescan  q quit";
const MISSING: &str = "-";
const SECONDS_PER_HOUR: u64 = 3_600;
const SECONDS_PER_MINUTE: u64 = 60;

fn widths(is_narrow: bool) -> Vec<Constraint> {
    let all = [
        Constraint::Fill(1),
        Constraint::Length(4),
        Constraint::Length(9),
        Constraint::Length(6),
        Constraint::Length(5),
        Constraint::Length(5),
        Constraint::Length(24),
        Constraint::Length(16),
        Constraint::Length(22),
    ];
    if is_narrow {
        NARROW_COLUMNS.iter().map(|&index| all[index]).collect()
    } else {
        all.to_vec()
    }
}

fn format_duration(seconds: u64) -> String {
    format!(
        "{}h{:02}",
        seconds / SECONDS_PER_HOUR,
        seconds % SECONDS_PER_HOUR / SECONDS_PER_MINUTE
    )
}

fn subtitle_style(state: &SubtitleState) -> Style {
    match state {
        SubtitleState::Failed(_) | SubtitleState::Missing => Style::new().red(),
        SubtitleState::Unknown => Style::new().dim(),
        _ => Style::new().green(),
    }
}

fn cells(app: &App, row: RowRef) -> [Cell<'static>; 9] {
    match row {
        RowRef::Film(index) => {
            let film = &app.library.films[index];
            let media = app.media_of(film);
            let text =
                |value: Option<String>| Cell::from(value.unwrap_or_else(|| MISSING.to_owned()));
            let state = app.subtitle(index);
            let flags: Vec<&str> = film.flags().into_iter().map(Flag::label).collect();
            [
                Cell::from(film.title.clone()),
                Cell::from(film.year.to_string()),
                Cell::from(format_size(film.size, false)),
                text(
                    media
                        .and_then(|info| info.duration_seconds)
                        .map(format_duration),
                ),
                text(media.and_then(super::media::MediaInfo::resolution)),
                text(media.and_then(|info| info.video_codec.clone())),
                Cell::from(state.to_string()).style(subtitle_style(state)),
                Cell::from(format_date(film.modified)),
                Cell::from(flags.join(", ")).yellow(),
            ]
        }
        RowRef::Unorganized(index) => {
            let entry = &app.library.unorganized[index];
            let blank = || Cell::from("");
            [
                Cell::from(entry.name.clone()),
                blank(),
                Cell::from(format_size(entry.size, false)),
                blank(),
                blank(),
                blank(),
                blank(),
                Cell::from(format_date(entry.modified)),
                Cell::from("not organized").yellow(),
            ]
        }
    }
}

fn pick<T: Clone>(all: &[T], is_narrow: bool) -> Vec<T> {
    if is_narrow {
        NARROW_COLUMNS
            .iter()
            .map(|&index| all[index].clone())
            .collect()
    } else {
        all.to_vec()
    }
}

fn table_widget(area: Rect, app: &App) -> Table<'static> {
    let is_narrow = area.width < NARROW_WIDTH;
    let header = Row::new(pick(&HEADER, is_narrow)).style(Style::new().bold().underlined());
    let rows = app
        .rows()
        .into_iter()
        .map(|row| Row::new(pick(&cells(app, row), is_narrow)));
    Table::new(rows, widths(is_narrow))
        .header(header)
        .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED))
}

fn tree_widget(app: &App) -> Table<'static> {
    let tree = &app.library.tree;
    let rows = size_tree::rows(tree, app.tree);
    let line = |size: u64, modified, label: String| {
        Row::new([
            Cell::from(Line::from(format_size(size, false)).right_aligned()),
            Cell::from(format_date(modified)),
            Cell::from(label),
        ])
    };
    let lines = rows.iter().map(|row| {
        line(
            row.node.size,
            row.node.modified,
            format!("{}{}", row.prefix, display_name(row.node)),
        )
    });
    Table::new(
        lines,
        [
            Constraint::Length(10),
            Constraint::Length(16),
            Constraint::Fill(1),
        ],
    )
    .header(line(tree.size, tree.modified, display_name(tree)).bold())
    .row_highlight_style(Style::new().add_modifier(Modifier::REVERSED))
}

fn footer(app: &App) -> Vec<Line<'static>> {
    let status = match app.mode {
        Mode::Table => {
            let shown = app.rows().len();
            let mut status = format!(
                "{shown} shown · {} · sort {}{} · filter {}",
                format_size(app.shown_size(), false),
                app.sort.label(),
                if app.is_reversed { " (reversed)" } else { "" },
                app.filter.label()
            );
            if !app.search.is_empty() || app.is_searching {
                let _ = write!(status, " · search \"{}\"", app.search);
                if app.is_searching {
                    status.push('▏');
                }
            }
            status
        }
        Mode::Tree => {
            let depth = app
                .tree
                .depth
                .map_or_else(|| "all".to_owned(), |depth| depth.to_string());
            let (files, folders) = app.library.tree.counts();
            format!(
                "Total {} · {files} file(s), {folders} folder(s) · depth {depth} · sort {:?}{}",
                format_size(app.library.tree.size, false),
                app.tree.sort,
                if app.tree.is_folders_only {
                    " · folders only"
                } else {
                    ""
                }
            )
        }
    };
    let keys = app.message.clone().unwrap_or_else(|| {
        if app.is_searching {
            "type to search · Enter keep · Esc clear".to_owned()
        } else if app.mode == Mode::Table {
            TABLE_KEYS.to_owned()
        } else {
            TREE_KEYS.to_owned()
        }
    });
    vec![Line::from(status).bold(), Line::from(keys).dim()]
}

/// Draw the whole dashboard.
pub fn render(frame: &mut Frame, app: &mut App) {
    let [main, bottom] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(2)]).areas(frame.area());
    let widget = match app.mode {
        Mode::Table => table_widget(main, app),
        Mode::Tree => tree_widget(app),
    };
    app.table_state.select(Some(app.selected));
    frame.render_stateful_widget(widget, main, &mut app.table_state);
    let lines = footer(app);
    let [status, keys] =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(bottom);
    for (line, area) in lines.into_iter().zip([status, keys]) {
        frame.render_widget(line, area);
    }
}

#[cfg(test)]
mod tests {
    use insta::assert_snapshot;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent};

    use super::*;
    use crate::app::tests::sample_app;

    /// Render with every date replaced: snapshots must not depend on the
    /// machine's time zone.
    fn draw(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut app = app.clone();
        terminal.draw(|frame| render(frame, &mut app)).unwrap();
        let mut masked = terminal.backend().to_string();
        for age in 0..=1_000_u64 {
            let stamp = format_date(
                std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(age),
            );
            masked = masked.replace(&stamp, "YYYY-MM-DD HH:MM");
        }
        masked
    }

    #[test]
    fn renders_the_film_table() {
        assert_snapshot!(draw(&sample_app(), 140, 9));
    }

    #[test]
    fn drops_columns_on_a_narrow_terminal() {
        assert_snapshot!(draw(&sample_app(), 80, 9));
    }

    #[test]
    fn renders_the_search_and_filter_footer() {
        let mut app = sample_app();
        app.handle_key(KeyEvent::from(KeyCode::Char('f')));
        app.handle_key(KeyEvent::from(KeyCode::Char('/')));
        app.handle_key(KeyEvent::from(KeyCode::Char('r')));
        assert_snapshot!(draw(&app, 120, 6));
    }

    #[test]
    fn renders_the_size_tree() {
        let mut app = sample_app();
        app.handle_key(KeyEvent::from(KeyCode::Char('t')));
        app.handle_key(KeyEvent::from(KeyCode::Char('+')));
        assert_snapshot!(draw(&app, 90, 16));
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(7_270), "2h01");
        assert_eq!(format_duration(59), "0h00");
    }
}
