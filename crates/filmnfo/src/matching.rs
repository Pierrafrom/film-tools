//! Pick the TMDB film for a folder without guessing (spec 005 R1, R2, D5).

use crate::nfo::MovieDetails;
use crate::tmdb::{Candidate, MovieDatabase, TmdbError};

/// Candidates offered when the match is not certain.
pub const MAX_CHOICES: usize = 5;
const FALLBACK_LANGUAGE: &str = "en-US";

/// The outcome of matching one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Match {
    /// Exactly one candidate fits.
    Exact(Candidate),
    /// Several or none fit well: the user decides.
    Ambiguous(Vec<Candidate>),
    /// TMDB knows nothing for that title.
    NotFound,
}

/// Lowercase letters and digits only, so punctuation and case do not matter.
pub fn normalize(title: &str) -> String {
    title
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn has_title(candidate: &Candidate, wanted: &str) -> bool {
    normalize(&candidate.title) == wanted
        || candidate
            .original_title
            .as_deref()
            .is_some_and(|original| normalize(original) == wanted)
}

/// Apply the rules of R1 to the search results for `title (year)`.
pub fn choose(title: &str, year: u16, candidates: Vec<Candidate>) -> Match {
    if candidates.is_empty() {
        return Match::NotFound;
    }
    let near = |candidate: &Candidate| {
        candidate
            .year
            .is_some_and(|found| found.abs_diff(year) <= 1)
    };
    let (mut close, others): (Vec<Candidate>, Vec<Candidate>) =
        candidates.into_iter().partition(near);
    if close.len() == 1 {
        return Match::Exact(close.remove(0));
    }
    let wanted = normalize(title);
    let same_title: Vec<&Candidate> = close
        .iter()
        .filter(|candidate| has_title(candidate, &wanted))
        .collect();
    if let [only] = same_title.as_slice() {
        return Match::Exact((*only).clone());
    }
    close.extend(others);
    close.truncate(MAX_CHOICES);
    Match::Ambiguous(close)
}

/// Fetch the details, completing an empty plot or tagline from English.
///
/// # Errors
///
/// A [`TmdbError`] from the first request; the English completion is best
/// effort and its failure is ignored.
pub fn details_with_fallback(
    database: &dyn MovieDatabase,
    id: u64,
    language: &str,
) -> Result<MovieDetails, TmdbError> {
    let mut details = database.details(id, language)?;
    let lacks_text = details.plot.is_none() || details.tagline.is_none();
    if lacks_text
        && !language.eq_ignore_ascii_case(FALLBACK_LANGUAGE)
        && let Ok(english) = database.details(id, FALLBACK_LANGUAGE)
    {
        details.plot = details.plot.or(english.plot);
        details.tagline = details.tagline.or(english.tagline);
    }
    Ok(details)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn candidate(id: u64, title: &str, year: Option<u16>) -> Candidate {
        Candidate {
            id,
            title: title.to_owned(),
            original_title: None,
            year,
            overview: String::new(),
        }
    }

    #[test]
    fn a_single_candidate_within_a_year_is_exact() {
        let found = vec![
            candidate(1, "Drive", Some(1997)),
            candidate(2, "Drive", Some(2012)),
        ];
        assert_eq!(
            choose("Drive", 2011, found),
            Match::Exact(candidate(2, "Drive", Some(2012)))
        );
    }

    #[test]
    fn two_close_candidates_are_told_apart_by_title() {
        let found = vec![
            candidate(1, "Drive Angry", Some(2011)),
            candidate(2, "Drive!", Some(2011)),
        ];
        assert_eq!(
            choose("Drive", 2011, found),
            Match::Exact(candidate(2, "Drive!", Some(2011)))
        );
    }

    #[test]
    fn the_original_title_counts_for_the_name() {
        let mut french = candidate(1, "Le Samouraï", Some(1967));
        french.original_title = Some("Le Samouraï".to_owned());
        let other = candidate(2, "Autre", Some(1967));
        assert_eq!(
            choose("Le Samouraï", 1967, vec![other, french.clone()]),
            Match::Exact(french)
        );
    }

    #[test]
    fn two_equally_good_candidates_are_ambiguous() {
        let found = vec![
            candidate(1, "Drive", Some(2011)),
            candidate(2, "Drive", Some(2012)),
        ];
        assert!(matches!(choose("Drive", 2011, found), Match::Ambiguous(list) if list.len() == 2));
    }

    #[test]
    fn nothing_near_in_year_is_ambiguous_not_exact_and_capped() {
        let found: Vec<Candidate> = (1..=8)
            .map(|id| candidate(id, "Drive", Some(1990)))
            .collect();
        assert!(
            matches!(choose("Drive", 2011, found), Match::Ambiguous(list) if list.len() == MAX_CHOICES)
        );
    }

    #[test]
    fn no_result_is_not_found_and_an_unknown_year_is_never_close() {
        assert_eq!(choose("Drive", 2011, vec![]), Match::NotFound);
        assert!(matches!(
            choose("Drive", 2011, vec![candidate(1, "Drive", None)]),
            Match::Ambiguous(_)
        ));
    }

    #[test]
    fn normalizes_case_and_punctuation() {
        assert_eq!(
            normalize("Mr. Nobody: Extended!"),
            normalize("mr nobody extended")
        );
    }

    struct Fake(RefCell<Vec<String>>);

    impl MovieDatabase for Fake {
        fn search(&self, _: &str, _: u16, _: &str) -> Result<Vec<Candidate>, TmdbError> {
            Ok(vec![])
        }

        fn details(&self, id: u64, language: &str) -> Result<MovieDetails, TmdbError> {
            self.0.borrow_mut().push(language.to_owned());
            let english = language == "en-US";
            Ok(MovieDetails {
                tmdb_id: id,
                title: "T".to_owned(),
                plot: english.then(|| "English plot".to_owned()),
                tagline: Some("kept".to_owned()),
                ..MovieDetails::default()
            })
        }
    }

    #[test]
    fn an_empty_french_plot_is_completed_from_english_only() {
        let fake = Fake(RefCell::new(vec![]));
        let details = details_with_fallback(&fake, 1, "fr-FR").unwrap();
        assert_eq!(details.plot.as_deref(), Some("English plot"));
        assert_eq!(details.tagline.as_deref(), Some("kept"));
        assert_eq!(*fake.0.borrow(), ["fr-FR", "en-US"]);
        let english = Fake(RefCell::new(vec![]));
        details_with_fallback(&english, 1, "en-US").unwrap();
        assert_eq!(
            *english.0.borrow(),
            ["en-US"],
            "no second request in English"
        );
    }
}
