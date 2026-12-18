//! One subtitle cue: a time range and its lines of text.

use crate::markup::{strip_tags, visible_length};
use crate::timestamp::Timestamp;

/// A subtitle shown from `start` to `end`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cue {
    /// When the cue appears.
    pub start: Timestamp,
    /// When the cue disappears.
    pub end: Timestamp,
    /// Lines of text as written, tags included, without line terminators.
    pub lines: Vec<String>,
}

impl Cue {
    /// Create a cue.
    pub fn new(start: Timestamp, end: Timestamp, lines: Vec<String>) -> Self {
        Self { start, end, lines }
    }

    /// Return how long the cue is shown, in milliseconds (0 if `end` is not after `start`).
    pub fn duration_millis(&self) -> u64 {
        self.end.millis_since(self.start)
    }

    /// Return each line as the viewer reads it (tags removed).
    pub fn visible_lines(&self) -> Vec<String> {
        self.lines.iter().map(|line| strip_tags(line)).collect()
    }

    /// Return the number of characters shown, line breaks excluded.
    pub fn visible_length(&self) -> usize {
        visible_length(&self.lines)
    }

    /// Tell whether the cue shows nothing (only spaces or tags).
    pub fn is_blank(&self) -> bool {
        self.visible_lines()
            .iter()
            .all(|line| line.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(lines: &[&str]) -> Cue {
        Cue::new(
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(3_500),
            lines.iter().map(|line| (*line).to_owned()).collect(),
        )
    }

    #[test]
    fn measures_duration_and_visible_length() {
        let cue = cue(&["<i>Cœur</i>", "à cœur"]);
        assert_eq!(cue.duration_millis(), 2_500);
        assert_eq!(cue.visible_length(), 10);
    }

    #[test]
    fn detects_blank_cues() {
        assert!(cue(&["<i> </i>", ""]).is_blank());
        assert!(!cue(&["-"]).is_blank());
    }
}
