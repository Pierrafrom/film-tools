//! Move cue times: a constant [`shift`] or a linear [`stretch`].

use thiserror::Error;

use crate::cue::Cue;
use crate::timestamp::{Offset, Timestamp};

/// A retiming that cannot be applied.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TimingError {
    /// A cue would start or end before 0.
    #[error("cue {cue} would start before 00:00:00,000 (use --clamp to cut it at zero)")]
    NegativeTime {
        /// 1-based number of the first cue concerned.
        cue: usize,
    },
    /// The two sync points of a linear map share the same source time.
    #[error("the two sync points must have different source times")]
    DegenerateMap,
    /// A framerate that is zero, negative or not a number.
    #[error("framerates must be positive numbers")]
    InvalidFramerate,
}

/// What to do with a time that would become negative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NegativeTimes {
    /// Refuse the whole operation.
    Reject,
    /// Cut it at 00:00:00,000.
    Clamp,
}

/// Shift every cue starting at or after `from` by `offset`.
///
/// # Errors
///
/// [`TimingError::NegativeTime`] when a time would become negative and
/// `negative` is [`NegativeTimes::Reject`].
pub fn shift(
    cues: &[Cue],
    offset: Offset,
    from: Timestamp,
    negative: NegativeTimes,
) -> Result<Vec<Cue>, TimingError> {
    retime(cues, from, negative, |time| offset.apply(time))
}

/// A linear time map `t' = scale * t + shift_ms`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearMap {
    scale: f64,
    shift_ms: f64,
}

impl LinearMap {
    /// The map that converts times from one framerate to another.
    ///
    /// A film sped up from 23.976 to 25 fps (PAL) runs shorter, so
    /// subtitles timed for 25 fps are stretched with `from_fps(25.0, 23.976)`.
    ///
    /// # Errors
    ///
    /// [`TimingError::InvalidFramerate`] for a non-positive or non-finite rate.
    pub fn from_fps(from: f64, to: f64) -> Result<Self, TimingError> {
        let is_valid = |rate: f64| rate.is_finite() && rate > 0.0;
        if !is_valid(from) || !is_valid(to) {
            return Err(TimingError::InvalidFramerate);
        }
        Ok(Self {
            scale: from / to,
            shift_ms: 0.0,
        })
    }

    /// The map through two sync points `(source, target)`.
    ///
    /// # Errors
    ///
    /// [`TimingError::DegenerateMap`] when both points have the same source time.
    pub fn through(
        first: (Timestamp, Timestamp),
        second: (Timestamp, Timestamp),
    ) -> Result<Self, TimingError> {
        let (source_a, target_a) = (millis(first.0), millis(first.1));
        let (source_b, target_b) = (millis(second.0), millis(second.1));
        let span = source_b - source_a;
        if span == 0.0 {
            return Err(TimingError::DegenerateMap);
        }
        let scale = (target_b - target_a) / span;
        Ok(Self {
            scale,
            shift_ms: target_a - scale * source_a,
        })
    }

    fn apply(self, time: Timestamp) -> Option<Timestamp> {
        let mapped = (self.scale * millis(time) + self.shift_ms).round();
        // Times are below 2^53 ms (285,000 years), so the float is exact.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "checked non-negative and finite just before"
        )]
        (mapped.is_finite() && mapped >= 0.0).then(|| Timestamp::from_millis(mapped as u64))
    }
}

#[expect(clippy::cast_precision_loss, reason = "times stay far below 2^53 ms")]
fn millis(time: Timestamp) -> f64 {
    time.as_millis() as f64
}

/// Apply a linear map to every cue.
///
/// # Errors
///
/// [`TimingError::NegativeTime`] when a time would become negative and
/// `negative` is [`NegativeTimes::Reject`].
pub fn stretch(
    cues: &[Cue],
    map: LinearMap,
    negative: NegativeTimes,
) -> Result<Vec<Cue>, TimingError> {
    retime(cues, Timestamp::default(), negative, |time| map.apply(time))
}

/// Map the times of every cue starting at or after `from`; `map` returns
/// `None` for a time that would become negative.
fn retime(
    cues: &[Cue],
    from: Timestamp,
    negative: NegativeTimes,
    map: impl Fn(Timestamp) -> Option<Timestamp>,
) -> Result<Vec<Cue>, TimingError> {
    cues.iter()
        .enumerate()
        .map(|(index, cue)| {
            if cue.start < from {
                return Ok(cue.clone());
            }
            let moved = |time| match (map(time), negative) {
                (Some(mapped), _) => Ok(mapped),
                (None, NegativeTimes::Clamp) => Ok(Timestamp::default()),
                (None, NegativeTimes::Reject) => Err(TimingError::NegativeTime { cue: index + 1 }),
            };
            Ok(Cue::new(
                moved(cue.start)?,
                moved(cue.end)?,
                cue.lines.clone(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: u64, end: u64) -> Cue {
        Cue::new(
            Timestamp::from_millis(start),
            Timestamp::from_millis(end),
            vec!["x".into()],
        )
    }

    fn times(cues: &[Cue]) -> Vec<(u64, u64)> {
        cues.iter()
            .map(|cue| (cue.start.as_millis(), cue.end.as_millis()))
            .collect()
    }

    #[test]
    fn shifts_every_cue() {
        let shifted = shift(
            &[cue(1_000, 2_000), cue(5_000, 6_000)],
            Offset::from_millis(1_500),
            Timestamp::default(),
            NegativeTimes::Reject,
        )
        .unwrap();
        assert_eq!(times(&shifted), [(2_500, 3_500), (6_500, 7_500)]);
    }

    #[test]
    fn shifts_only_from_a_time() {
        let shifted = shift(
            &[cue(1_000, 2_000), cue(5_000, 6_000)],
            Offset::from_millis(-500),
            Timestamp::from_millis(5_000),
            NegativeTimes::Reject,
        )
        .unwrap();
        assert_eq!(times(&shifted), [(1_000, 2_000), (4_500, 5_500)]);
    }

    #[test]
    fn rejects_or_clamps_negative_times() {
        let cues = [cue(5_000, 6_000), cue(300, 2_000)];
        let rejected = shift(
            &cues,
            Offset::from_millis(-1_000),
            Timestamp::default(),
            NegativeTimes::Reject,
        );
        assert_eq!(rejected, Err(TimingError::NegativeTime { cue: 2 }));
        let clamped = shift(
            &cues,
            Offset::from_millis(-1_000),
            Timestamp::default(),
            NegativeTimes::Clamp,
        )
        .unwrap();
        assert_eq!(times(&clamped), [(4_000, 5_000), (0, 1_000)]);
    }

    #[test]
    fn stretches_between_framerates() {
        let map = LinearMap::from_fps(25.0, 23.976).unwrap();
        let stretched = stretch(
            &[cue(0, 1_000), cue(60_000, 61_000)],
            map,
            NegativeTimes::Reject,
        )
        .unwrap();
        assert_eq!(times(&stretched), [(0, 1_043), (62_563, 63_605)]);
    }

    #[test]
    fn maps_through_two_sync_points() {
        let map = LinearMap::through(
            (
                Timestamp::from_millis(10_000),
                Timestamp::from_millis(12_000),
            ),
            (
                Timestamp::from_millis(110_000),
                Timestamp::from_millis(117_000),
            ),
        )
        .unwrap();
        let stretched = stretch(
            &[cue(10_000, 11_000), cue(60_000, 61_000)],
            map,
            NegativeTimes::Reject,
        )
        .unwrap();
        assert_eq!(times(&stretched), [(12_000, 13_050), (64_500, 65_550)]);
    }

    #[test]
    fn rejects_invalid_maps() {
        let point = (Timestamp::from_millis(1_000), Timestamp::from_millis(2_000));
        assert_eq!(
            LinearMap::through(point, point),
            Err(TimingError::DegenerateMap)
        );
        assert_eq!(
            LinearMap::from_fps(0.0, 25.0),
            Err(TimingError::InvalidFramerate)
        );
        assert_eq!(
            LinearMap::from_fps(25.0, f64::NAN),
            Err(TimingError::InvalidFramerate)
        );
    }

    proptest::proptest! {
        #[test]
        fn shift_then_unshift_is_identity(start in 0_u64..10_000_000, length in 0_u64..10_000, offset in 0_i64..1_000_000) {
            let original = [cue(start, start + length)];
            let there = shift(&original, Offset::from_millis(offset), Timestamp::default(), NegativeTimes::Reject).unwrap();
            let back = shift(&there, Offset::from_millis(-offset), Timestamp::default(), NegativeTimes::Reject).unwrap();
            proptest::prop_assert_eq!(back, original.to_vec());
        }
    }
}
