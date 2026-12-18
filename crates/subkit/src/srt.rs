//! SRT parsing (lenient) and writing (normalized: renumbered, LF, UTF-8).

use thiserror::Error;

use crate::cue::Cue;
use crate::timestamp::{TimeParseError, Timestamp};

const ARROW: &str = "-->";
const BOM: char = '\u{feff}';

/// Why an SRT text could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SrtError {
    /// A timing line (`start --> end`) whose times cannot be read.
    #[error("line {line}: {source}")]
    BadTiming {
        /// 1-based line number in the (decoded) file.
        line: usize,
        /// What was wrong with the time.
        source: TimeParseError,
    },
    /// A line where a cue number or timing line was expected.
    #[error(
        "line {line}: expected a cue timing (`00:00:01,000 --> 00:00:02,000`), found `{found}`"
    )]
    UnexpectedLine {
        /// 1-based line number.
        line: usize,
        /// The line, truncated.
        found: String,
    },
    /// No cue with visible text.
    #[error("no subtitle cue found")]
    NoCue,
}

/// A cue dropped because it shows nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DroppedCue {
    /// 1-based position among the cues of the input.
    pub position: usize,
    /// When it would have appeared.
    pub start: Timestamp,
}

/// The result of parsing an SRT text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSrt {
    /// Cues with visible text, in file order.
    pub cues: Vec<Cue>,
    /// Cues removed because they were blank.
    pub dropped: Vec<DroppedCue>,
}

/// Return `text` with CRLF, CR and runs of CR (`\r\r\n`) turned into LF,
/// and the number of runs that were not a plain CRLF.
pub fn normalize_line_endings(text: &str) -> (String, usize) {
    let mut normalized = String::with_capacity(text.len());
    let mut stray = 0;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '\r' {
            normalized.push(character);
            continue;
        }
        let mut run = 1;
        while characters.next_if_eq(&'\r').is_some() {
            run += 1;
        }
        let has_line_feed = characters.next_if_eq(&'\n').is_some();
        if run > 1 || !has_line_feed {
            stray += 1;
        }
        normalized.push('\n');
    }
    (normalized, stray)
}

fn is_timing_line(line: &str) -> bool {
    line.contains(ARROW)
}

fn is_cue_number(line: &str) -> bool {
    let trimmed = line.trim();
    !trimmed.is_empty() && trimmed.bytes().all(|byte| byte.is_ascii_digit())
}

fn parse_timing(line: &str, line_number: usize) -> Result<(Timestamp, Timestamp), SrtError> {
    let bad_timing = |source| SrtError::BadTiming {
        line: line_number,
        source,
    };
    let (start, rest) = line.split_once(ARROW).unwrap_or((line, ""));
    // Some files add position coordinates after the end time (`X1:… X2:…`).
    let end = rest.split_whitespace().next().unwrap_or("");
    let start = start.parse().map_err(bad_timing)?;
    let end = end.parse().map_err(bad_timing)?;
    Ok((start, end))
}

fn starts_next_cue(lines: &[&str], index: usize) -> bool {
    is_cue_number(lines[index])
        && lines
            .get(index + 1)
            .is_some_and(|next| is_timing_line(next))
}

fn truncated(line: &str) -> String {
    const MAX_SHOWN: usize = 40;
    line.chars().take(MAX_SHOWN).collect()
}

/// Parse an SRT text.
///
/// Lenient about what real files get wrong: BOM, any line endings,
/// missing or wrong cue numbers, missing blank line between cues, extra
/// blank lines, `.` before milliseconds, position coordinates after the
/// end time. Blank cues are dropped and listed in [`ParsedSrt::dropped`].
///
/// # Errors
///
/// [`SrtError::BadTiming`] for an unreadable time, [`SrtError::UnexpectedLine`]
/// for text where a cue should start, [`SrtError::NoCue`] when nothing is left.
///
/// # Examples
///
/// ```
/// let parsed = subkit::srt::parse("1\n00:00:01,000 --> 00:00:02,500\nBonjour\n")?;
/// assert_eq!(parsed.cues[0].lines, ["Bonjour"]);
/// # Ok::<(), subkit::srt::SrtError>(())
/// ```
pub fn parse(text: &str) -> Result<ParsedSrt, SrtError> {
    let (normalized, _) = normalize_line_endings(text.strip_prefix(BOM).unwrap_or(text));
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut cues = Vec::new();
    let mut dropped = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if starts_next_cue(&lines, index) {
            index += 1;
            continue;
        }
        if !is_timing_line(line) {
            return Err(SrtError::UnexpectedLine {
                line: index + 1,
                found: truncated(line),
            });
        }
        let (start, end) = parse_timing(line, index + 1)?;
        index += 1;
        let mut text_lines = Vec::new();
        while index < lines.len()
            && !lines[index].trim().is_empty()
            && !starts_next_cue(&lines, index)
        {
            text_lines.push(lines[index].trim_end().to_owned());
            index += 1;
        }
        let cue = Cue::new(start, end, text_lines);
        if cue.is_blank() {
            dropped.push(DroppedCue {
                position: cues.len() + dropped.len() + 1,
                start,
            });
        } else {
            cues.push(cue);
        }
    }
    if cues.is_empty() {
        return Err(SrtError::NoCue);
    }
    Ok(ParsedSrt { cues, dropped })
}

/// Write cues as SRT: numbered from 1, LF line endings, a blank line after each cue.
pub fn write(cues: &[Cue]) -> String {
    let mut output = String::new();
    for (index, cue) in cues.iter().enumerate() {
        output.push_str(&(index + 1).to_string());
        output.push('\n');
        output.push_str(&cue.start.to_string());
        output.push_str(" --> ");
        output.push_str(&cue.end.to_string());
        output.push('\n');
        output.push_str(&cue.lines.join("\n"));
        output.push_str("\n\n");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "1\n00:00:01,000 --> 00:00:02,500\nBonjour\nà vous\n\n2\n00:00:03,000 --> 00:00:04,000\nAu revoir\n";

    #[test]
    fn parses_a_well_formed_file() {
        let parsed = parse(SAMPLE).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(parsed.cues[0].lines, ["Bonjour", "à vous"]);
        assert_eq!(parsed.cues[1].start, Timestamp::from_millis(3_000));
    }

    #[test]
    fn write_then_parse_round_trips() {
        let parsed = parse(SAMPLE).unwrap();
        assert_eq!(write(&parsed.cues), format!("{SAMPLE}\n"));
        assert_eq!(parse(&write(&parsed.cues)).unwrap(), parsed);
    }

    #[test]
    fn tolerates_bom_crlf_numbers_and_blank_lines() {
        let messy = "\u{feff}\r\n\r\n7\r\n00:00:01.000 --> 00:00:02,500 X1:10 X2:20\r\nBonjour\r\n\r\n\r\n00:00:03,000-->00:00:04,000\r\nAu revoir";
        let parsed = parse(messy).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(parsed.cues[0].end, Timestamp::from_millis(2_500));
        assert_eq!(parsed.cues[1].lines, ["Au revoir"]);
    }

    #[test]
    fn splits_cues_missing_their_blank_line() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\nUn\n2\n00:00:03,000 --> 00:00:04,000\nDeux\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.cues.len(), 2);
        assert_eq!(parsed.cues[0].lines, ["Un"]);
    }

    #[test]
    fn keeps_number_only_text_lines() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\n1984\n";
        assert_eq!(parse(text).unwrap().cues[0].lines, ["1984"]);
    }

    #[test]
    fn drops_blank_cues_and_reports_them() {
        let text = "1\n00:00:01,000 --> 00:00:02,000\n<i> </i>\n\n2\n00:00:03,000 --> 00:00:04,000\nDeux\n";
        let parsed = parse(text).unwrap();
        assert_eq!(parsed.cues.len(), 1);
        assert_eq!(
            parsed.dropped,
            [DroppedCue {
                position: 1,
                start: Timestamp::from_millis(1_000)
            }]
        );
    }

    #[test]
    fn reports_the_line_of_a_bad_timing() {
        let text =
            "1\n00:00:01,000 --> 00:00:02,000\nUn\n\n2\n00:00:0x,000 --> 00:00:04,000\nDeux\n";
        assert!(matches!(
            parse(text),
            Err(SrtError::BadTiming { line: 6, .. })
        ));
    }

    #[test]
    fn reports_unexpected_text() {
        assert!(matches!(
            parse("Bonjour\n"),
            Err(SrtError::UnexpectedLine { line: 1, .. })
        ));
    }

    #[test]
    fn rejects_files_without_cues() {
        assert_eq!(parse(""), Err(SrtError::NoCue));
        assert_eq!(parse("\n\n"), Err(SrtError::NoCue));
    }

    #[test]
    fn counts_stray_carriage_returns() {
        assert_eq!(
            normalize_line_endings("a\r\nb\r\r\nc\rd"),
            ("a\nb\nc\nd".to_owned(), 2)
        );
    }

    fn cue_strategy() -> impl proptest::strategy::Strategy<Value = Cue> {
        use proptest::prelude::*;
        let line = "[a-zA-Zéœ ,.?!'<>/]{1,40}".prop_filter("visible text", |line| {
            !crate::markup::strip_tags(line).trim().is_empty()
        });
        (
            0_u64..10_000_000,
            0_u64..10_000,
            proptest::collection::vec(line, 1..4),
        )
            .prop_map(|(start, length, lines)| {
                let lines = lines
                    .into_iter()
                    .map(|line| line.trim().to_owned())
                    .collect();
                Cue::new(
                    Timestamp::from_millis(start),
                    Timestamp::from_millis(start + length),
                    lines,
                )
            })
    }

    proptest::proptest! {
        #[test]
        fn parse_of_write_gives_back_the_cues(cues in proptest::collection::vec(cue_strategy(), 1..20)) {
            let reparsed = parse(&write(&cues)).unwrap();
            proptest::prop_assert_eq!(reparsed.cues, cues);
        }

        #[test]
        fn parse_never_panics(text in "\\PC{0,400}") {
            let _ = parse(&text);
        }

        #[test]
        fn normalized_text_has_no_carriage_return(text in "[a\\r\\n]{0,50}") {
            proptest::prop_assert!(!normalize_line_endings(&text).0.contains('\r'));
        }
    }
}
