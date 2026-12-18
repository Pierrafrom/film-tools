//! Subtitle times: [`Timestamp`] (a point in the film) and [`Offset`] (a signed shift).

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

const MS_PER_SECOND: u64 = 1_000;
const MS_PER_MINUTE: u64 = 60 * MS_PER_SECOND;
const MS_PER_HOUR: u64 = 60 * MS_PER_MINUTE;
const MAX_FRACTION_DIGITS: usize = 3;

/// A time that could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid time `{text}`: {reason}")]
pub struct TimeParseError {
    text: String,
    reason: &'static str,
}

impl TimeParseError {
    fn new(text: &str, reason: &'static str) -> Self {
        Self {
            text: text.to_owned(),
            reason,
        }
    }
}

/// A point in the film, in milliseconds from the start.
///
/// Parsed from `HH:MM:SS,mmm` (SRT), and leniently from `MM:SS`, a `.`
/// before the fraction, or a fraction of one or two digits (`1:02.5` is
/// 62.5 s). Displayed in the SRT form, hours padded to two digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Timestamp(u64);

impl Timestamp {
    /// Create a timestamp from milliseconds.
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// Return the time in milliseconds.
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// Return `self - earlier` in milliseconds, or 0 when `earlier` is later.
    pub const fn millis_since(self, earlier: Self) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hours = self.0 / MS_PER_HOUR;
        let minutes = self.0 % MS_PER_HOUR / MS_PER_MINUTE;
        let seconds = self.0 % MS_PER_MINUTE / MS_PER_SECOND;
        let millis = self.0 % MS_PER_SECOND;
        write!(
            formatter,
            "{hours:02}:{minutes:02}:{seconds:02},{millis:03}"
        )
    }
}

fn parse_number(text: &str, field: &str) -> Result<u64, TimeParseError> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(TimeParseError::new(text, "expected digits"));
    }
    field
        .parse()
        .map_err(|_| TimeParseError::new(text, "number too large"))
}

fn parse_fraction(text: &str, field: &str) -> Result<u64, TimeParseError> {
    if field.len() > MAX_FRACTION_DIGITS {
        return Err(TimeParseError::new(text, "more than 3 fraction digits"));
    }
    let value = parse_number(text, field)?;
    let padding = u32::try_from(MAX_FRACTION_DIGITS - field.len()).unwrap_or(0);
    Ok(value * 10_u64.pow(padding))
}

impl FromStr for Timestamp {
    type Err = TimeParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        let (clock, fraction) = match trimmed.find([',', '.']) {
            Some(index) => (&trimmed[..index], Some(&trimmed[index + 1..])),
            None => (trimmed, None),
        };
        let fields: Vec<&str> = clock.split(':').collect();
        let (hours, minutes, seconds) = match fields.as_slice() {
            [hours, minutes, seconds] => (parse_number(text, hours)?, *minutes, *seconds),
            [minutes, seconds] => (0, *minutes, *seconds),
            _ => return Err(TimeParseError::new(text, "expected [HH:]MM:SS[,mmm]")),
        };
        let minutes = parse_number(text, minutes)?;
        let seconds = parse_number(text, seconds)?;
        if minutes >= 60 || seconds >= 60 {
            return Err(TimeParseError::new(
                text,
                "minutes and seconds must be below 60",
            ));
        }
        let millis = fraction.map_or(Ok(0), |field| parse_fraction(text, field))?;
        hours
            .checked_mul(MS_PER_HOUR)
            .and_then(|total| total.checked_add(minutes * MS_PER_MINUTE))
            .and_then(|total| total.checked_add(seconds * MS_PER_SECOND + millis))
            .map(Self)
            .ok_or_else(|| TimeParseError::new(text, "time too large"))
    }
}

/// A signed time shift in milliseconds.
///
/// Parsed from `+1.5s`, `-200ms`, `250ms`, or a signed timestamp such as
/// `-00:00:01,500`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Offset(i64);

impl Offset {
    /// Create an offset from signed milliseconds.
    pub const fn from_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// Return the offset in signed milliseconds.
    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// Apply the offset, returning `None` when the result would be negative.
    pub fn apply(self, time: Timestamp) -> Option<Timestamp> {
        let millis = i128::from(time.as_millis()) + i128::from(self.0);
        u64::try_from(millis).ok().map(Timestamp::from_millis)
    }
}

impl fmt::Display for Offset {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:+}ms", self.0)
    }
}

fn parse_seconds(text: &str, number: &str) -> Result<u64, TimeParseError> {
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let whole = parse_number(text, whole)?;
    let fraction = if fraction.is_empty() {
        0
    } else {
        parse_fraction(text, fraction)?
    };
    whole
        .checked_mul(MS_PER_SECOND)
        .and_then(|millis| millis.checked_add(fraction))
        .ok_or_else(|| TimeParseError::new(text, "offset too large"))
}

impl FromStr for Offset {
    type Err = TimeParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let trimmed = text.trim();
        let (is_negative, magnitude) = match trimmed.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
        };
        let millis = if let Some(number) = magnitude.strip_suffix("ms") {
            parse_number(text, number)?
        } else if let Some(number) = magnitude.strip_suffix('s') {
            parse_seconds(text, number)?
        } else if magnitude.contains(':') {
            magnitude.parse::<Timestamp>()?.as_millis()
        } else {
            return Err(TimeParseError::new(
                text,
                "expected a unit (`ms`, `s`) or [HH:]MM:SS[,mmm]",
            ));
        };
        let millis =
            i64::try_from(millis).map_err(|_| TimeParseError::new(text, "offset too large"))?;
        Ok(Self(if is_negative { -millis } else { millis }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timestamp(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn parses_srt_timestamp() {
        assert_eq!(timestamp("01:02:03,456").as_millis(), 3_723_456);
    }

    #[test]
    fn accepts_period_short_fraction_and_missing_hours() {
        assert_eq!(timestamp("00:00:01.5").as_millis(), 1_500);
        assert_eq!(timestamp("1:02.25").as_millis(), 62_250);
        assert_eq!(timestamp(" 00:00:07 ").as_millis(), 7_000);
    }

    #[test]
    fn accepts_hours_above_99() {
        assert_eq!(timestamp("123:00:00,000").as_millis(), 123 * MS_PER_HOUR);
        assert_eq!(timestamp("123:00:00,000").to_string(), "123:00:00,000");
    }

    #[test]
    fn rejects_malformed_timestamps() {
        for text in [
            "",
            "00:61:00,000",
            "aa:00:00,000",
            "00:00:00,1234",
            "1",
            "1:2:3:4",
        ] {
            assert!(text.parse::<Timestamp>().is_err(), "{text:?} should fail");
        }
    }

    #[test]
    fn displays_in_srt_form() {
        assert_eq!(
            Timestamp::from_millis(3_723_456).to_string(),
            "01:02:03,456"
        );
        assert_eq!(Timestamp::from_millis(5).to_string(), "00:00:00,005");
    }

    #[test]
    fn parses_offsets_in_every_form() {
        let cases = [
            ("+1.5s", 1_500),
            ("-200ms", -200),
            ("250ms", 250),
            ("2s", 2_000),
            ("-00:00:01,500", -1_500),
            ("+01:00,000", 60_000),
        ];
        for (text, millis) in cases {
            assert_eq!(
                text.parse::<Offset>().unwrap().as_millis(),
                millis,
                "{text}"
            );
        }
    }

    #[test]
    fn rejects_offset_without_unit() {
        assert!("150".parse::<Offset>().is_err());
        assert!("-1.5m".parse::<Offset>().is_err());
    }

    #[test]
    fn applies_offset_and_refuses_negative_results() {
        let start = Timestamp::from_millis(1_000);
        assert_eq!(
            Offset::from_millis(-400).apply(start),
            Some(Timestamp::from_millis(600))
        );
        assert_eq!(Offset::from_millis(-1_001).apply(start), None);
    }

    proptest::proptest! {
        #[test]
        fn display_then_parse_round_trips(millis in 0_u64..(1_000 * MS_PER_HOUR)) {
            let original = Timestamp::from_millis(millis);
            proptest::prop_assert_eq!(original.to_string().parse::<Timestamp>(), Ok(original));
        }
    }
}
