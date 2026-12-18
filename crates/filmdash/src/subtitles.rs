//! French subtitle state of a film (spec 004 D2), from the media facts,
//! `Subs/` and fetch-subs' history.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::library::Film;
use crate::media::MediaInfo;

/// ISO 639 tags meaning French.
const FRENCH_TAGS: [&str; 3] = ["fre", "fra", "fr"];
const REJECTED: &str = "rejected";

/// One attempt fetch-subs recorded for a film.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Attempt {
    /// `accepted` or `rejected`.
    pub outcome: String,
    /// Why a candidate was rejected (`sync-failed`).
    #[serde(default)]
    pub reason: Option<String>,
}

/// What fetch-subs remembers about a film.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct FilmRecord {
    /// Downloads tried, oldest first.
    #[serde(default)]
    pub attempts: Vec<Attempt>,
    /// The original language set with `fetch-subs set-original`.
    #[serde(default)]
    pub original_language: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StateFile {
    #[serde(default)]
    films: HashMap<String, FilmRecord>,
}

/// fetch-subs' history, by `Title (Year)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FetchSubsHistory {
    films: HashMap<String, FilmRecord>,
}

impl FetchSubsHistory {
    /// Read `state.json`; a missing or unreadable file gives no history.
    pub fn load(path: &Path) -> Self {
        let films = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<StateFile>(&text).ok())
            .map_or_default(|state| state.films);
        Self { films }
    }

    /// The record of a film, if fetch-subs ever handled it.
    pub fn get(&self, key: &str) -> Option<&FilmRecord> {
        self.films.get(key)
    }
}

/// The French subtitle state shown in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubtitleState {
    /// The original audio is French: no subtitles needed.
    FrenchAudio,
    /// A French subtitle track is in the video.
    Embedded,
    /// Only `Subs/… .fr.srt`.
    Srt,
    /// fetch-subs' last attempt was rejected for this reason.
    Failed(String),
    /// No French subtitles.
    Missing,
    /// Unknown without probing the video.
    Unknown,
}

impl SubtitleState {
    /// Tell whether the film still needs French subtitles.
    pub const fn is_missing(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::Missing)
    }
}

impl fmt::Display for SubtitleState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FrenchAudio => formatter.write_str("fr audio"),
            Self::Embedded => formatter.write_str("embedded"),
            Self::Srt => formatter.write_str("srt"),
            Self::Failed(reason) => write!(formatter, "failed ({reason})"),
            Self::Missing => formatter.write_str("missing"),
            Self::Unknown => formatter.write_str("?"),
        }
    }
}

fn is_french(tag: &str) -> bool {
    FRENCH_TAGS.contains(&tag.to_lowercase().as_str())
}

/// Decide the state of `film`, first match wins (D2).
pub fn french_state(
    film: &Film,
    media: Option<&MediaInfo>,
    record: Option<&FilmRecord>,
) -> SubtitleState {
    let original = record
        .and_then(|record| record.original_language.as_deref())
        .or_else(|| media?.audio_languages.first().map(String::as_str));
    if original.is_some_and(is_french) {
        return SubtitleState::FrenchAudio;
    }
    if media.is_some_and(|media| media.subtitle_languages.iter().any(|tag| is_french(tag))) {
        return SubtitleState::Embedded;
    }
    if film.has_french_srt {
        return SubtitleState::Srt;
    }
    if let Some(attempt) = record.and_then(|record| record.attempts.last())
        && attempt.outcome == REJECTED
    {
        return SubtitleState::Failed(
            attempt
                .reason
                .clone()
                .filter(|reason| !reason.is_empty())
                .unwrap_or_else(|| REJECTED.to_owned()),
        );
    }
    // With no video there is nothing to probe, and nothing to subtitle yet.
    if media.is_none() && !film.videos.is_empty() {
        SubtitleState::Unknown
    } else {
        SubtitleState::Missing
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::SystemTime;

    use super::*;

    fn film(has_french_srt: bool) -> Film {
        Film {
            title: "Mandy".into(),
            year: 2018,
            folder: PathBuf::from("Mandy (2018)"),
            collection: None,
            videos: Vec::new(),
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
            has_nfo: true,
            has_french_srt,
            is_duplicate: false,
        }
    }

    fn media(audio: &[&str], subtitles: &[&str]) -> MediaInfo {
        MediaInfo {
            audio_languages: audio.iter().map(|tag| (*tag).to_owned()).collect(),
            subtitle_languages: subtitles.iter().map(|tag| (*tag).to_owned()).collect(),
            ..MediaInfo::default()
        }
    }

    fn rejected(reason: &str) -> FilmRecord {
        FilmRecord {
            attempts: vec![Attempt {
                outcome: "rejected".into(),
                reason: Some(reason.into()),
            }],
            original_language: None,
        }
    }

    #[test]
    fn follows_the_decision_order() {
        let english = media(&["eng"], &[]);
        assert_eq!(
            french_state(&film(true), Some(&media(&["fre"], &[])), None),
            SubtitleState::FrenchAudio
        );
        assert_eq!(
            french_state(&film(true), Some(&media(&["eng"], &["fre"])), None),
            SubtitleState::Embedded
        );
        assert_eq!(
            french_state(&film(true), Some(&english), None),
            SubtitleState::Srt
        );
        let failed = french_state(&film(false), Some(&english), Some(&rejected("sync-failed")));
        assert_eq!(failed.to_string(), "failed (sync-failed)");
        assert!(failed.is_missing());
        assert_eq!(
            french_state(&film(false), Some(&english), None),
            SubtitleState::Missing
        );
        let mut probed_later = film(false);
        probed_later.videos.push(PathBuf::from("a.mkv"));
        assert_eq!(
            french_state(&probed_later, None, None),
            SubtitleState::Unknown
        );
        assert_eq!(
            french_state(&film(false), None, None),
            SubtitleState::Missing,
            "no video"
        );
        let empty_reason = rejected("");
        assert_eq!(
            french_state(&film(false), Some(&english), Some(&empty_reason)).to_string(),
            "failed (rejected)"
        );
    }

    #[test]
    fn the_original_language_override_wins_over_track_one() {
        let dubbed = media(&["eng"], &[]);
        let record = FilmRecord {
            attempts: Vec::new(),
            original_language: Some("fre".into()),
        };
        assert_eq!(
            french_state(&film(false), Some(&dubbed), Some(&record)),
            SubtitleState::FrenchAudio
        );
    }

    #[test]
    fn loads_the_fetch_subs_state() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("state.json");
        fs::write(
            &path,
            r#"{"version": 1, "films": {"13 Assassins (2010)": {"attempts": [
                {"file_id": 1, "outcome": "rejected", "reason": "sync-failed", "at": "x"}],
                "embedded": null}}}"#,
        )
        .unwrap();
        let history = FetchSubsHistory::load(&path);
        assert_eq!(
            history.get("13 Assassins (2010)").unwrap().attempts[0]
                .reason
                .as_deref(),
            Some("sync-failed")
        );
        assert_eq!(
            FetchSubsHistory::load(&folder.path().join("missing.json")),
            FetchSubsHistory::default()
        );
    }
}
