//! Diagnose a subtitle file: readability limits, broken timing, damaged characters.
//!
//! Limits follow the Netflix French timed-text style guide, the strictest
//! public French reference (spec 002, decision D1).

use std::fmt;

use serde::Serialize;

use crate::cue::Cue;
use crate::decode::{Decoded, SourceEncoding};
use crate::repair::{has_unrepairable_damage, repair};
use crate::split::would_split;
use crate::srt::ParsedSrt;
use crate::timestamp::Timestamp;

/// Highest reading speed, in characters per second.
pub const MAX_CHARACTERS_PER_SECOND: f64 = 17.0;
/// Longest line, in characters.
pub const MAX_LINE_LENGTH: usize = 42;
/// Most lines in one cue.
pub const MAX_LINES: usize = 2;
/// Shortest cue duration, in milliseconds (5/6 s, 20 frames at 24 fps).
pub const MIN_DURATION_MS: u64 = 833;
/// Longest cue duration, in milliseconds.
pub const MAX_DURATION_MS: u64 = 7_000;

const MS_PER_SECOND: f64 = 1_000.0;

/// How serious a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Worth knowing, nothing to fix.
    Info,
    /// A readability limit is exceeded.
    Warning,
    /// Broken timing or text a viewer cannot read.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        })
    }
}

/// The rule a finding breaks; its kebab-case name is the stable rule id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rule {
    /// The file was not UTF-8.
    Encoding,
    /// Characters `subkit repair` can fix.
    RepairableCharacters,
    /// Characters lost for good.
    CorruptedCharacters,
    /// A cue with no visible text was dropped.
    EmptyCue,
    /// End not after start.
    BadTiming,
    /// A cue starts before the previous one.
    OutOfOrder,
    /// A cue is still shown when the next one starts.
    Overlap,
    /// Above the reading-speed limit.
    ReadingSpeed,
    /// A line above the length limit.
    LineLength,
    /// Too many lines.
    LineCount,
    /// Shown too briefly.
    TooShort,
    /// Shown too long.
    TooLong,
    /// Several speakers in one cue.
    MultiSpeaker,
}

impl Rule {
    /// Return the rule id, as used in the JSON report.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Encoding => "encoding",
            Self::RepairableCharacters => "repairable-characters",
            Self::CorruptedCharacters => "corrupted-characters",
            Self::EmptyCue => "empty-cue",
            Self::BadTiming => "bad-timing",
            Self::OutOfOrder => "out-of-order",
            Self::Overlap => "overlap",
            Self::ReadingSpeed => "reading-speed",
            Self::LineLength => "line-length",
            Self::LineCount => "line-count",
            Self::TooShort => "too-short",
            Self::TooLong => "too-long",
            Self::MultiSpeaker => "multi-speaker",
        }
    }

    /// Return the severity of a finding of this rule.
    pub const fn severity(self) -> Severity {
        match self {
            Self::Encoding | Self::EmptyCue | Self::MultiSpeaker => Severity::Info,
            Self::RepairableCharacters
            | Self::ReadingSpeed
            | Self::LineLength
            | Self::LineCount
            | Self::TooShort
            | Self::TooLong => Severity::Warning,
            Self::CorruptedCharacters | Self::BadTiming | Self::OutOfOrder | Self::Overlap => {
                Severity::Error
            }
        }
    }
}

/// One problem found in the file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// The rule broken.
    pub rule: Rule,
    /// Its severity.
    pub severity: Severity,
    /// 1-based cue number in the input, `None` for file-level findings.
    pub cue: Option<usize>,
    /// When the cue starts, `HH:MM:SS,mmm`.
    pub start: Option<String>,
    /// What is wrong, for a human.
    pub message: String,
}

impl Finding {
    fn file(rule: Rule, message: String) -> Self {
        Self {
            rule,
            severity: rule.severity(),
            cue: None,
            start: None,
            message,
        }
    }

    fn cue(rule: Rule, number: usize, start: Timestamp, message: String) -> Self {
        Self {
            rule,
            severity: rule.severity(),
            cue: Some(number),
            start: Some(start.to_string()),
            message,
        }
    }
}

/// Everything `check` found in one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// The file as named on the command line.
    pub file: String,
    /// How it was decoded.
    pub encoding: SourceEncoding,
    /// Number of cues with visible text.
    pub cues: usize,
    /// Findings, file-level first, then by cue.
    pub findings: Vec<Finding>,
}

impl Report {
    /// Count the findings of a severity.
    pub fn count(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|finding| finding.severity == severity)
            .count()
    }
}

fn file_findings(decoded: &Decoded, parsed: &ParsedSrt) -> Vec<Finding> {
    let mut findings = Vec::new();
    if !decoded.encoding.is_utf8() {
        findings.push(Finding::file(
            Rule::Encoding,
            format!("read as {}; any subkit output is UTF-8", decoded.encoding),
        ));
    }
    let (repaired, stats) = repair(&decoded.text);
    let fixable = stats.control_characters + stats.ae_for_oe;
    if fixable > 0 {
        findings.push(Finding::file(
            Rule::RepairableCharacters,
            format!(
                "{fixable} damaged characters (such as `œ` shown as nothing); run `subkit repair`"
            ),
        ));
    }
    if has_unrepairable_damage(&repaired) {
        findings.push(Finding::file(
            Rule::CorruptedCharacters,
            "characters lost for good (`\u{fffd}`, or UTF-8 read as Windows-1252 like `Ã©`); find another subtitle".to_owned(),
        ));
    }
    findings.extend(parsed.dropped.iter().map(|dropped| {
        Finding::cue(
            Rule::EmptyCue,
            dropped.position,
            dropped.start,
            "cue with no visible text, dropped from any output".to_owned(),
        )
    }));
    findings
}

#[expect(
    clippy::cast_precision_loss,
    reason = "cue lengths and durations are small"
)]
fn characters_per_second(cue: &Cue) -> Option<f64> {
    let duration = cue.duration_millis();
    (duration > 0).then(|| cue.visible_length() as f64 * MS_PER_SECOND / duration as f64)
}

fn cue_findings(
    number: usize,
    cue: &Cue,
    next: Option<&Cue>,
    previous: Option<&Cue>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut add = |rule, message| findings.push(Finding::cue(rule, number, cue.start, message));
    if cue.end <= cue.start {
        add(
            Rule::BadTiming,
            format!("ends at {}, not after its start", cue.end),
        );
    }
    if previous.is_some_and(|previous| cue.start < previous.start) {
        add(
            Rule::OutOfOrder,
            "starts before the previous cue".to_owned(),
        );
    }
    if let Some(next) = next.filter(|next| cue.end > next.start && next.start >= cue.start) {
        add(
            Rule::Overlap,
            format!("still shown when the next cue starts ({})", next.start),
        );
    }
    if let Some(speed) =
        characters_per_second(cue).filter(|speed| *speed > MAX_CHARACTERS_PER_SECOND)
    {
        add(
            Rule::ReadingSpeed,
            format!("{speed:.1} characters per second (max {MAX_CHARACTERS_PER_SECOND})"),
        );
    }
    for line in cue.visible_lines() {
        let length = line.chars().count();
        if length > MAX_LINE_LENGTH {
            add(
                Rule::LineLength,
                format!("line of {length} characters (max {MAX_LINE_LENGTH})"),
            );
        }
    }
    if cue.lines.len() > MAX_LINES {
        add(
            Rule::LineCount,
            format!("{} lines (max {MAX_LINES})", cue.lines.len()),
        );
    }
    let duration = cue.duration_millis();
    if duration > 0 && duration < MIN_DURATION_MS {
        add(
            Rule::TooShort,
            format!("shown {duration} ms (min {MIN_DURATION_MS})"),
        );
    }
    if duration > MAX_DURATION_MS {
        add(
            Rule::TooLong,
            format!("shown {duration} ms (max {MAX_DURATION_MS})"),
        );
    }
    if would_split(cue) {
        add(
            Rule::MultiSpeaker,
            "several speakers; `subkit split` gives each one a cue".to_owned(),
        );
    }
    findings
}

/// Check a decoded and parsed subtitle file.
///
/// `decoded` is the raw decoded text (before any repair), so damaged
/// characters are still visible; `parsed` is that text parsed.
pub fn check(file: &str, decoded: &Decoded, parsed: &ParsedSrt) -> Report {
    let mut findings = file_findings(decoded, parsed);
    let cues = &parsed.cues;
    for (index, cue) in cues.iter().enumerate() {
        let previous = index.checked_sub(1).and_then(|before| cues.get(before));
        findings.extend(cue_findings(index + 1, cue, cues.get(index + 1), previous));
    }
    Report {
        file: file.to_owned(),
        encoding: decoded.encoding,
        cues: cues.len(),
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::decode;
    use crate::srt::parse;

    fn report(bytes: &[u8]) -> Report {
        let decoded = decode(bytes);
        let parsed = parse(&decoded.text).unwrap();
        check("test.srt", &decoded, &parsed)
    }

    fn rules(report: &Report) -> Vec<&'static str> {
        report
            .findings
            .iter()
            .map(|finding| finding.rule.id())
            .collect()
    }

    #[test]
    fn clean_file_has_no_findings() {
        let report = report("1\n00:00:01,000 --> 00:00:03,000\nBonjour à tous.\n".as_bytes());
        assert!(report.findings.is_empty(), "{:?}", report.findings);
        assert_eq!(report.cues, 1);
    }

    #[test]
    fn reports_a_non_utf8_encoding() {
        let report = report(b"1\n00:00:01,000 --> 00:00:03,000\nL'\xe9t\xe9\n");
        assert_eq!(rules(&report), ["encoding"]);
    }

    #[test]
    fn reports_repairable_characters() {
        let report =
            report("1\n00:00:01,000 --> 00:00:03,000\nMon c\u{9c}ur, ma sæur\n".as_bytes());
        assert_eq!(rules(&report), ["repairable-characters"]);
        assert!(report.findings[0].message.starts_with("2 damaged"));
    }

    #[test]
    fn reports_unrepairable_characters_as_error() {
        let report = report("1\n00:00:01,000 --> 00:00:03,000\nC'Ã©tait\n".as_bytes());
        assert_eq!(rules(&report), ["corrupted-characters"]);
        assert_eq!(report.count(Severity::Error), 1);
    }

    #[test]
    fn reports_timing_problems() {
        let text = "1\n00:00:05,000 --> 00:00:04,000\nA\n\n2\n00:00:03,000 --> 00:00:04,500\nB\n\n3\n00:00:04,000 --> 00:00:05,000\nC\n";
        let report = report(text.as_bytes());
        assert_eq!(rules(&report), ["bad-timing", "out-of-order", "overlap"]);
    }

    #[test]
    fn reports_readability_limits() {
        let long_line = "a".repeat(43);
        let text = format!(
            "1\n00:00:01,000 --> 00:00:01,500\n{long_line}\nb\nc\n\n2\n00:00:02,000 --> 00:00:10,000\nLong.\n"
        );
        let report = report(text.as_bytes());
        assert_eq!(
            rules(&report),
            [
                "reading-speed",
                "line-length",
                "line-count",
                "too-short",
                "too-long"
            ]
        );
        assert_eq!(report.count(Severity::Warning), 5);
    }

    #[test]
    fn reports_multi_speaker_and_empty_cues() {
        let text = "1\n00:00:01,000 --> 00:00:04,000\n- Tu viens ?\n- Oui.\n\n2\n00:00:05,000 --> 00:00:06,000\n<i></i>\n";
        let report = report(text.as_bytes());
        assert_eq!(rules(&report), ["empty-cue", "multi-speaker"]);
        assert_eq!(report.findings[0].cue, Some(2));
    }

    #[test]
    fn serializes_rule_ids_and_severities() {
        let report = report(b"1\n00:00:01,000 --> 00:00:03,000\nma s\xe6ur\n");
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["encoding"], "windows1252");
        assert_eq!(json["findings"][1]["rule"], "repairable-characters");
        assert_eq!(json["findings"][1]["severity"], "warning");
    }
}
