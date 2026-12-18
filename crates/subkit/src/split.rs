//! Give each speaker of a dialogue cue its own cue.
//!
//! French subtitling puts a question and its answer in one two-line cue,
//! each line opened by a dash. The text carries no timing for the speaker
//! change, so each speaker gets [`MIN_SPEAKER_CUE_MS`] and the rest of the
//! cue's duration is shared in proportion to their characters (the
//! reading-speed basis subtitle editors use); the floor keeps short answers
//! readable. Same rule as fetch-subs (spec 001 R34).

use crate::cue::Cue;
use crate::markup::{Segment, Tag, segments, split_leading_tags, visible_length};
use crate::timestamp::Timestamp;

/// Shortest time a speaker's piece of a split cue is shown, in milliseconds.
pub const MIN_SPEAKER_CUE_MS: u64 = 600;

const SPEAKER_DASHES: [char; 3] = ['-', '\u{2013}', '\u{2014}'];

/// The lines one speaker says, dash removed, tags kept.
type Turn = Vec<String>;

/// Return the line without its speaker dash when it opens with one.
fn without_speaker_dash(line: &str) -> Option<String> {
    let (tags, rest) = split_leading_tags(line);
    let spoken = rest.trim_start().strip_prefix(SPEAKER_DASHES)?;
    Some(format!("{tags}{}", spoken.trim_start()))
}

fn turns(cue: &Cue) -> Vec<Turn> {
    let mut turns: Vec<Turn> = Vec::new();
    for line in &cue.lines {
        match (without_speaker_dash(line), turns.last_mut()) {
            (Some(spoken), _) => turns.push(vec![spoken]),
            (None, Some(current)) => current.push(line.clone()),
            (None, None) => turns.push(vec![line.clone()]),
        }
    }
    turns
}

/// Close the tags left open at the end of each piece and reopen them at
/// the start of the next one, so every piece is balanced on its own.
fn balance_tags(pieces: &mut [Turn]) {
    let mut open: Vec<(String, String)> = Vec::new();
    for piece in pieces {
        let reopened: String = open.iter().map(|(_, raw)| raw.as_str()).collect();
        for line in piece.iter() {
            for segment in segments(line) {
                match segment {
                    Segment::Tag(_, Tag::Open { name, raw }) => open.push((name, raw.to_owned())),
                    Segment::Tag(_, Tag::Close { name }) => {
                        if let Some(position) =
                            open.iter().rposition(|(open_name, _)| *open_name == name)
                        {
                            open.remove(position);
                        }
                    }
                    Segment::Tag(_, Tag::Other) | Segment::Text(_) => {}
                }
            }
        }
        if let Some(first) = piece.first_mut() {
            first.insert_str(0, &reopened);
        }
        let mut closing = String::new();
        for (name, _) in open.iter().rev() {
            closing.push_str("</");
            closing.push_str(name);
            closing.push('>');
        }
        if let Some(last) = piece.last_mut() {
            last.push_str(&closing);
        }
    }
}

/// Split one cue into one cue per speaker, or return it unchanged.
fn split_cue(cue: &Cue) -> Vec<Cue> {
    let mut turns = turns(cue);
    let count = u64::try_from(turns.len()).unwrap_or(u64::MAX);
    if count < 2 {
        return vec![cue.clone()];
    }
    let Some(spare) = cue
        .duration_millis()
        .checked_sub(MIN_SPEAKER_CUE_MS.saturating_mul(count))
    else {
        return vec![cue.clone()];
    };
    // Measured before balancing: reopened tags must not count as text.
    let lengths: Vec<u64> = turns
        .iter()
        .map(|turn| u64::try_from(visible_length(turn)).unwrap_or(u64::MAX))
        .collect();
    let total = lengths.iter().sum::<u64>().max(1);
    balance_tags(&mut turns);
    let origin = cue.start.as_millis();
    let mut start = cue.start;
    let mut spoken = 0;
    let mut pieces = Vec::with_capacity(turns.len());
    for (index, (turn, length)) in (1_u64..).zip(turns.into_iter().zip(lengths)) {
        spoken += length;
        // Saturating: an absurd input (hours-long cue) must not panic.
        let spare_share = spare.saturating_mul(spoken) / total;
        let end = Timestamp::from_millis(
            origin
                .saturating_add(MIN_SPEAKER_CUE_MS.saturating_mul(index))
                .saturating_add(spare_share),
        );
        pieces.push(Cue::new(start, end, turn));
        start = end;
    }
    if let Some(last) = pieces.last_mut() {
        last.end = cue.end;
    }
    pieces
}

/// Tell whether [`split_cues`] would change this cue.
pub fn would_split(cue: &Cue) -> bool {
    split_cue(cue).len() > 1
}

/// Split every multi-speaker cue into one cue per speaker.
///
/// A speaker turn starts at a line opened by a dash (`-`, en or em dash,
/// possibly after formatting tags); lines before the first dash form the
/// first turn, so a question line followed by an `- answer` line is split
/// too. A cue too short to give every turn [`MIN_SPEAKER_CUE_MS`] is kept
/// whole. Tags open across a split point are closed and reopened.
///
/// # Examples
///
/// ```
/// use subkit::{split::split_cues, srt};
///
/// let parsed = srt::parse("1\n00:00:01,000 --> 00:00:04,000\n- Tu viens ?\n- Oui.\n")?;
/// let split = split_cues(&parsed.cues);
/// assert_eq!(split.len(), 2);
/// assert_eq!(split[1].lines, ["Oui."]);
/// # Ok::<(), subkit::srt::SrtError>(())
/// ```
pub fn split_cues(cues: &[Cue]) -> Vec<Cue> {
    cues.iter().flat_map(split_cue).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(start: u64, end: u64, lines: &[&str]) -> Cue {
        Cue::new(
            Timestamp::from_millis(start),
            Timestamp::from_millis(end),
            lines.iter().map(|line| (*line).to_owned()).collect(),
        )
    }

    fn times(cues: &[Cue]) -> Vec<(u64, u64)> {
        cues.iter()
            .map(|cue| (cue.start.as_millis(), cue.end.as_millis()))
            .collect()
    }

    #[test]
    fn splits_a_two_speaker_cue_by_character_share() {
        // 4 s, 2 turns: 1200 ms of floors, 2800 ms shared 18:4 by characters.
        let split = split_cues(&[cue(10_000, 14_000, &["- Tu viens ce soir ?", "- Oui."])]);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].lines, ["Tu viens ce soir ?"]);
        assert_eq!(split[1].lines, ["Oui."]);
        assert_eq!(times(&split), [(10_000, 12_890), (12_890, 14_000)]);
    }

    #[test]
    fn lines_before_the_first_dash_form_the_first_turn() {
        let split = split_cues(&[cue(0, 3_000, &["Tu viens ?", "- Non."])]);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].lines, ["Tu viens ?"]);
    }

    #[test]
    fn accepts_en_and_em_dashes_and_multi_line_turns() {
        let split = split_cues(&[cue(0, 6_000, &["\u{2013} Un", "deux", "\u{2014}Trois"])]);
        assert_eq!(split.len(), 2);
        assert_eq!(split[0].lines, ["Un", "deux"]);
        assert_eq!(split[1].lines, ["Trois"]);
    }

    #[test]
    fn keeps_cues_too_short_for_the_floor() {
        let original = cue(0, 1_100, &["- Oui ?", "- Non."]);
        assert_eq!(
            split_cues(std::slice::from_ref(&original)),
            std::slice::from_ref(&original)
        );
        assert!(!would_split(&original));
    }

    #[test]
    fn keeps_single_speaker_cues() {
        let original = cue(0, 3_000, &["Bonjour", "à tous"]);
        assert_eq!(split_cues(std::slice::from_ref(&original)), [original]);
    }

    #[test]
    fn balances_tags_across_pieces() {
        let split = split_cues(&[cue(0, 4_000, &["<i>- Tu viens ?", "- Oui.</i>"])]);
        assert_eq!(split[0].lines, ["<i>Tu viens ?</i>"]);
        assert_eq!(split[1].lines, ["<i>Oui.</i>"]);
    }

    #[test]
    fn keeps_tags_before_the_dash() {
        let split = split_cues(&[cue(0, 4_000, &["<i>- Tu viens ?</i>", "<i>- Oui.</i>"])]);
        assert_eq!(split[0].lines, ["<i>Tu viens ?</i>"]);
        assert_eq!(split[1].lines, ["<i>Oui.</i>"]);
    }

    #[test]
    fn closes_nested_tags_in_reverse_order() {
        let split = split_cues(&[cue(0, 4_000, &["<b><i>- Un", "- Deux</i></b>"])]);
        assert_eq!(split[0].lines, ["<b><i>Un</i></b>"]);
        assert_eq!(split[1].lines, ["<b><i>Deux</i></b>"]);
    }

    proptest::proptest! {
        #[test]
        fn pieces_cover_the_cue_without_gaps(
            duration in 0_u64..20_000,
            first in "[a-z ]{0,30}",
            second in "[a-z ]{0,30}",
        ) {
            let original = cue(1_000, 1_000 + duration, &[&format!("- {first}"), &format!("- {second}")]);
            let split = split_cues(std::slice::from_ref(&original));
            proptest::prop_assert_eq!(split[0].start, original.start);
            proptest::prop_assert_eq!(split[split.len() - 1].end, original.end);
            for pair in split.windows(2) {
                proptest::prop_assert_eq!(pair[0].end, pair[1].start);
                proptest::prop_assert!(pair[0].duration_millis() >= MIN_SPEAKER_CUE_MS);
            }
        }
    }
}
