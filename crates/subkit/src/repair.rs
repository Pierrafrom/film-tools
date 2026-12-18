//! Repair the character damage French subtitles commonly carry.
//!
//! A Windows-1252 file converted to UTF-8 as if it were Latin-1 keeps its
//! Windows-1252-only characters as C1 control characters (`œ` becomes
//! U+009C), which players render as nothing (`c ur`). Some uploaders also
//! type `æ` for `œ`. Both are repaired. Damage that cannot be undone
//! (U+FFFD, UTF-8 read as Windows-1252) is only detected.

use std::str::Chars;

use encoding_rs::WINDOWS_1252;
use serde::Serialize;

use crate::srt::normalize_line_endings;

const C1_CONTROLS: std::ops::RangeInclusive<char> = '\u{80}'..='\u{9f}';
const REPLACEMENT_CHARACTER: char = '\u{fffd}';

/// What [`repair`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct RepairStats {
    /// C1 control characters mapped to their Windows-1252 meaning.
    pub control_characters: usize,
    /// `æ`/`Æ` replaced by `œ`/`Œ`.
    pub ae_for_oe: usize,
    /// Runs of carriage returns that were not a plain line ending.
    pub stray_carriage_returns: usize,
}

impl RepairStats {
    /// Return the total number of fixes.
    pub const fn total(self) -> usize {
        self.control_characters + self.ae_for_oe + self.stray_carriage_returns
    }
}

/// Map a C1 control character to its Windows-1252 meaning, if it has one.
fn windows_1252_meaning(character: char) -> Option<char> {
    if !C1_CONTROLS.contains(&character) {
        return None;
    }
    let bytes = [u8::try_from(u32::from(character)).ok()?];
    let (decoded, _) = WINDOWS_1252.decode_without_bom_handling(&bytes);
    decoded
        .chars()
        .next()
        .filter(|meaning| *meaning != character)
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Return the `œ` an `æ` would stand for.
const fn ligature_for(character: char) -> Option<char> {
    match character {
        'æ' => Some('œ'),
        'Æ' => Some('Œ'),
        _ => None,
    }
}

/// Tell whether an `æ` between `previous` and `following` stands for `œ`:
/// before `u`, or as `æil` starting a word. Neither occurs in French with a
/// real `æ`.
fn stands_for_oe(previous: Option<char>, mut following: Chars<'_>) -> bool {
    let next = following.next();
    if matches!(next, Some('u' | 'U')) {
        return true;
    }
    let starts_word = previous.is_none_or(|before| !is_word_character(before));
    starts_word && matches!(next, Some('i' | 'I')) && matches!(following.next(), Some('l' | 'L'))
}

/// Undo the repairable character damage of decoded subtitle text.
///
/// Returns the repaired text (line endings normalized to LF) and what was
/// fixed. The five C1 controls with no Windows-1252 meaning are left as
/// they are; [`has_unrepairable_damage`] reports them.
///
/// # Examples
///
/// ```
/// let (text, stats) = subkit::repair::repair("c\u{9c}ur et Ænone, æil");
/// assert_eq!(text, "cœur et Ænone, œil");
/// assert_eq!(stats.control_characters, 1);
/// assert_eq!(stats.ae_for_oe, 1);
/// ```
pub fn repair(text: &str) -> (String, RepairStats) {
    let (normalized, stray_carriage_returns) = normalize_line_endings(text);
    let mut stats = RepairStats {
        stray_carriage_returns,
        ..RepairStats::default()
    };
    let mut repaired = String::with_capacity(normalized.len());
    let mut previous = None;
    let mut rest = normalized.chars();
    while let Some(character) = rest.next() {
        let fixed = if let Some(meaning) = windows_1252_meaning(character) {
            stats.control_characters += 1;
            meaning
        } else if let Some(oe) = ligature_for(character)
            && stands_for_oe(previous, rest.clone())
        {
            stats.ae_for_oe += 1;
            oe
        } else {
            character
        };
        repaired.push(fixed);
        previous = Some(fixed);
    }
    (repaired, stats)
}

/// Tell whether text carries damage [`repair`] cannot undo: U+FFFD (lost
/// characters), C1 controls with no Windows-1252 meaning, or UTF-8 read
/// as Windows-1252 (`Ã©` for `é`, `Å“` for `œ`, `â€` for typographic
/// punctuation).
pub fn has_unrepairable_damage(text: &str) -> bool {
    let characters: Vec<char> = text.chars().collect();
    characters.iter().enumerate().any(|(index, &character)| {
        let next = characters.get(index + 1).copied();
        match character {
            REPLACEMENT_CHARACTER => true,
            control if C1_CONTROLS.contains(&control) => true,
            'Ã' => next.is_some_and(|following| ('\u{80}'..='\u{bf}').contains(&following)),
            'Å' => matches!(next, Some('\u{201c}' | '\u{2019}')),
            'â' => next == Some('€'),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_c1_controls_to_windows_1252() {
        let (text, stats) = repair("c\u{9c}ur \u{85} \u{92}");
        assert_eq!(text, "cœur … ’");
        assert_eq!(stats.control_characters, 3);
    }

    #[test]
    fn leaves_unassigned_controls() {
        let (text, stats) = repair("a\u{81}b");
        assert_eq!(text, "a\u{81}b");
        assert_eq!(stats.total(), 0);
        assert!(has_unrepairable_damage(&text));
    }

    #[test]
    fn replaces_ae_standing_for_oe() {
        let (text, stats) = repair("sæur, Æuvre, un æil, Æil");
        assert_eq!(text, "sœur, Œuvre, un œil, Œil");
        assert_eq!(stats.ae_for_oe, 4);
    }

    #[test]
    fn keeps_real_ae() {
        let (text, stats) = repair("curriculum vitæ, Lætitia, Cæsar, mæil");
        assert_eq!(text, "curriculum vitæ, Lætitia, Cæsar, mæil");
        assert_eq!(stats.ae_for_oe, 0);
    }

    #[test]
    fn removes_stray_carriage_returns() {
        let (text, stats) = repair("un\r\r\ndeux\r\n");
        assert_eq!(text, "un\ndeux\n");
        assert_eq!(stats.stray_carriage_returns, 1);
    }

    #[test]
    fn detects_unrepairable_damage() {
        for damaged in ["Ã©tÃ©", "cÅ“ur", "Câ€™est", "perdu \u{fffd}"] {
            assert!(has_unrepairable_damage(damaged), "{damaged}");
        }
        assert!(!has_unrepairable_damage("À l'été, Ça, Å, â."));
    }

    proptest::proptest! {
        #[test]
        fn repair_is_idempotent(text in "[a-zæÆuiIlL \\u{80}-\\u{9f}\\r\\n]{0,60}") {
            let (once, _) = repair(&text);
            let (twice, stats) = repair(&once);
            proptest::prop_assert_eq!(twice, once);
            proptest::prop_assert_eq!(stats.total(), 0);
        }
    }
}
