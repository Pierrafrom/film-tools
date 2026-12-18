//! The TMDB v3 API (spec 005 D2, R9) behind the [`MovieDatabase`] trait.

use std::fmt;
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::nfo::{CastMember, MovieDetails};

/// Where the real service lives.
pub const DEFAULT_BASE_URL: &str = "https://api.themoviedb.org/3";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(10);
/// A v4 read access token is a JWT: long, with dots. A v3 key is 32 hex digits.
const TOKEN_MIN_LENGTH: usize = 60;
const STATUS_UNAUTHORIZED: u16 = 401;
const STATUS_RATE_LIMITED: u16 = 429;

/// What can go wrong talking to TMDB.
#[derive(Debug, thiserror::Error)]
pub enum TmdbError {
    /// HTTP 401.
    #[error("TMDB rejected the API key (HTTP 401): check TMDB_API_KEY")]
    InvalidKey,
    /// HTTP 429 after the one retry.
    #[error("TMDB rate limit reached: try again in a minute")]
    RateLimited,
    /// Any other unexpected status.
    #[error("TMDB answered HTTP {0}")]
    Status(u16),
    /// DNS, connection or timeout.
    #[error("cannot reach TMDB: {0}")]
    Network(String),
    /// A body that is not the expected JSON.
    #[error("unexpected TMDB answer: {0}")]
    Format(String),
}

/// A search hit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// TMDB id.
    pub id: u64,
    /// Title in the requested language.
    pub title: String,
    /// Title in the original language.
    pub original_title: Option<String>,
    /// Release year, when known.
    pub year: Option<u16>,
    /// Plot summary, possibly empty.
    pub overview: String,
}

/// What filmnfo needs from a movie database.
pub trait MovieDatabase {
    /// Search films by title and year.
    ///
    /// # Errors
    ///
    /// A [`TmdbError`] when the service cannot be reached or refuses.
    fn search(&self, title: &str, year: u16, language: &str) -> Result<Vec<Candidate>, TmdbError>;

    /// Fetch the full record of one film.
    ///
    /// # Errors
    ///
    /// A [`TmdbError`] when the service cannot be reached or refuses.
    fn details(&self, id: u64, language: &str) -> Result<MovieDetails, TmdbError>;
}

/// How the key is sent: a v3 key as a query parameter, a v4 token as Bearer.
#[derive(Clone, PartialEq, Eq)]
pub enum Credentials {
    /// A v3 API key.
    ApiKey(String),
    /// A v4 read access token.
    Token(String),
}

impl Credentials {
    /// Tell the two kinds apart by shape; `None` for an empty value.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.is_empty() {
            None
        } else if value.len() >= TOKEN_MIN_LENGTH && value.contains('.') {
            Some(Self::Token(value.to_owned()))
        } else {
            Some(Self::ApiKey(value.to_owned()))
        }
    }
}

// A derived `Debug` would print the secret in any `{:?}` or panic message.
impl fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::ApiKey(_) => "Credentials::ApiKey(<redacted>)",
            Self::Token(_) => "Credentials::Token(<redacted>)",
        })
    }
}

/// The real TMDB client.
#[derive(Debug)]
pub struct Tmdb {
    agent: ureq::Agent,
    base_url: String,
    credentials: Credentials,
}

impl Tmdb {
    /// A client for `base_url` (no trailing slash).
    pub fn new(base_url: &str, credentials: Credentials) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            // 4xx/5xx come back as responses so 429 can be retried.
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            agent,
            base_url: base_url.trim_end_matches('/').to_owned(),
            credentials,
        }
    }

    fn send(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<(u16, Option<Duration>, String), TmdbError> {
        let mut request = self.agent.get(format!("{}{path}", self.base_url));
        for (key, value) in query {
            request = request.query(key, value);
        }
        request = match &self.credentials {
            Credentials::ApiKey(key) => request.query("api_key", key),
            Credentials::Token(token) => request.header("Authorization", format!("Bearer {token}")),
        };
        let mut response = request
            .call()
            .map_err(|error| TmdbError::Network(error.to_string()))?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|error| TmdbError::Network(error.to_string()))?;
        Ok((status, retry_after, body))
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, TmdbError> {
        let mut result = self.send(path, query)?;
        if result.0 == STATUS_RATE_LIMITED {
            thread::sleep(
                result
                    .1
                    .unwrap_or(Duration::from_secs(1))
                    .min(MAX_RETRY_DELAY),
            );
            result = self.send(path, query)?;
        }
        let (status, _, body) = result;
        match status {
            200..=299 => {
                serde_json::from_str(&body).map_err(|error| TmdbError::Format(error.to_string()))
            }
            STATUS_UNAUTHORIZED => Err(TmdbError::InvalidKey),
            STATUS_RATE_LIMITED => Err(TmdbError::RateLimited),
            other => Err(TmdbError::Status(other)),
        }
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    results: Vec<SearchHit>,
}

#[derive(Deserialize)]
struct SearchHit {
    id: u64,
    #[serde(default)]
    title: String,
    original_title: Option<String>,
    release_date: Option<String>,
    overview: Option<String>,
}

#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct CastEntry {
    #[serde(default)]
    name: String,
    character: Option<String>,
}

#[derive(Deserialize)]
struct CrewEntry {
    #[serde(default)]
    name: String,
    #[serde(default)]
    job: String,
}

#[derive(Deserialize, Default)]
struct Credits {
    #[serde(default)]
    cast: Vec<CastEntry>,
    #[serde(default)]
    crew: Vec<CrewEntry>,
}

#[derive(Deserialize)]
struct DetailsResponse {
    id: u64,
    imdb_id: Option<String>,
    #[serde(default)]
    title: String,
    original_title: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
    runtime: Option<u32>,
    release_date: Option<String>,
    vote_average: Option<f64>,
    vote_count: Option<u64>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    production_countries: Vec<Named>,
    #[serde(default)]
    production_companies: Vec<Named>,
    #[serde(default)]
    credits: Credits,
}

/// The year of a `YYYY-MM-DD` date.
fn year_of(date: Option<&str>) -> Option<u16> {
    date?.get(..4)?.parse().ok()
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.trim().is_empty())
}

fn names(items: Vec<Named>) -> Vec<String> {
    items
        .into_iter()
        .map(|item| item.name)
        .filter(|name| !name.is_empty())
        .collect()
}

fn crew_named(crew: &[CrewEntry], jobs: &[&str]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for entry in crew
        .iter()
        .filter(|entry| jobs.contains(&entry.job.as_str()))
    {
        if !found.contains(&entry.name) {
            found.push(entry.name.clone());
        }
    }
    found
}

impl From<DetailsResponse> for MovieDetails {
    fn from(response: DetailsResponse) -> Self {
        let directors = crew_named(&response.credits.crew, &["Director"]);
        let writers = crew_named(&response.credits.crew, &["Screenplay", "Writer", "Novel"]);
        Self {
            tmdb_id: response.id,
            imdb_id: non_empty(response.imdb_id),
            title: response.title,
            original_title: non_empty(response.original_title),
            plot: non_empty(response.overview),
            tagline: non_empty(response.tagline),
            runtime_minutes: response.runtime,
            premiered: non_empty(response.release_date),
            // TMDB reports 0 for a film nobody voted on.
            rating: response
                .vote_average
                .filter(|_| response.vote_count.unwrap_or(0) > 0),
            votes: response.vote_count.filter(|votes| *votes > 0),
            genres: names(response.genres),
            countries: names(response.production_countries),
            studios: names(response.production_companies),
            directors,
            writers,
            cast: response
                .credits
                .cast
                .into_iter()
                .filter(|member| !member.name.is_empty())
                .map(|member| CastMember {
                    name: member.name,
                    role: non_empty(member.character),
                })
                .collect(),
        }
    }
}

impl MovieDatabase for Tmdb {
    fn search(&self, title: &str, year: u16, language: &str) -> Result<Vec<Candidate>, TmdbError> {
        let year = year.to_string();
        let base = [
            ("query", title),
            ("language", language),
            ("include_adult", "false"),
        ];
        let mut filtered = base.to_vec();
        filtered.push(("year", &year));
        let mut response: SearchResponse = self.get("/search/movie", &filtered)?;
        if response.results.is_empty() {
            // The folder year may be a year off TMDB's date: `choose` applies
            // the one-year tolerance, so search again without the filter.
            response = self.get("/search/movie", &base)?;
        }
        Ok(response
            .results
            .into_iter()
            .map(|hit| Candidate {
                id: hit.id,
                year: year_of(hit.release_date.as_deref()),
                title: hit.title,
                original_title: non_empty(hit.original_title),
                overview: hit.overview.unwrap_or_default(),
            })
            .collect())
    }

    fn details(&self, id: u64, language: &str) -> Result<MovieDetails, TmdbError> {
        let response: DetailsResponse = self.get(
            &format!("/movie/{id}"),
            &[("language", language), ("append_to_response", "credits")],
        )?;
        Ok(response.into())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    use super::*;

    /// A one-thread HTTP server answering the given `(status, headers, body)`
    /// in order; yields each request head it received.
    pub(crate) fn serve(answers: Vec<(u16, &'static str, String)>) -> (String, Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (sender, receiver) = channel();
        thread::spawn(move || {
            for (status, headers, body) in answers {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut head = Vec::new();
                let mut byte = [0_u8; 1];
                while !head.ends_with(b"\r\n\r\n")
                    && stream.read(&mut byte).is_ok_and(|read| read == 1)
                {
                    head.push(byte[0]);
                }
                let _ = sender.send(String::from_utf8_lossy(&head).into_owned());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (base, receiver)
    }

    const DETAILS: &str = r#"{"id":64690,"imdb_id":"tt0780504","title":"Drive","original_title":"Drive",
        "overview":"A stuntman.","tagline":"","runtime":100,"release_date":"2011-09-15",
        "vote_average":7.58,"vote_count":12000,"genres":[{"id":1,"name":"Drama"}],
        "production_countries":[{"name":"United States of America"}],
        "production_companies":[{"name":"Bold Films"}],
        "credits":{"cast":[{"name":"Ryan Gosling","character":"Driver"}],
        "crew":[{"name":"Nicolas Winding Refn","job":"Director"},{"name":"Hossein Amini","job":"Screenplay"},
        {"name":"Hossein Amini","job":"Writer"},{"name":"Someone","job":"Gaffer"}]}}"#;

    fn client(base: &str) -> Tmdb {
        Tmdb::new(base, Credentials::ApiKey("secret-key".to_owned()))
    }

    #[test]
    fn tells_a_v3_key_from_a_v4_token() {
        assert_eq!(
            Credentials::parse(" abc123 "),
            Some(Credentials::ApiKey("abc123".to_owned()))
        );
        let token = format!("{}.{}.{}", "a".repeat(30), "b".repeat(30), "c".repeat(10));
        assert_eq!(Credentials::parse(&token), Some(Credentials::Token(token)));
        assert_eq!(Credentials::parse("  "), None);
    }

    #[test]
    fn debug_output_never_shows_the_secret() {
        let text = format!("{:?}", Credentials::ApiKey("secret-key".to_owned()));
        assert!(!text.contains("secret-key"));
    }

    #[test]
    fn searches_with_the_key_in_the_query() {
        let body = r#"{"results":[{"id":64690,"title":"Drive","original_title":"Drive","release_date":"2011-09-15","overview":"x"},
            {"id":9,"title":"No date","release_date":""}]}"#;
        let (base, requests) = serve(vec![(200, "", body.to_owned())]);
        let found = client(&base).search("Drive & Co", 2011, "fr-FR").unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].id, found[0].year), (64690, Some(2011)));
        assert_eq!(found[1].year, None);
        let head = requests.recv().unwrap();
        assert!(head.starts_with("GET /search/movie?"), "{head}");
        assert!(
            head.contains("query=Drive%20%26%20Co") && head.contains("year=2011"),
            "{head}"
        );
        assert!(
            head.contains("language=fr-FR") && head.contains("api_key=secret-key"),
            "{head}"
        );
    }

    #[test]
    fn searches_again_without_the_year_when_the_filtered_search_is_empty() {
        let found = r#"{"results":[{"id":5,"title":"Foo","release_date":"2012-05-01"}]}"#;
        let (base, requests) = serve(vec![
            (200, "", r#"{"results":[]}"#.to_owned()),
            (200, "", found.to_owned()),
        ]);
        let candidates = client(&base).search("Foo", 2011, "fr-FR").unwrap();
        assert_eq!(candidates[0].year, Some(2012));
        let (first, second) = (requests.recv().unwrap(), requests.recv().unwrap());
        assert!(first.contains("year=2011"), "{first}");
        assert!(!second.contains("year="), "{second}");
    }

    #[test]
    fn fetches_details_with_credits_and_a_bearer_token() {
        let (base, requests) = serve(vec![(200, "", DETAILS.to_owned())]);
        let token = format!("{}.{}.{}", "a".repeat(30), "b".repeat(30), "c".repeat(10));
        let details = Tmdb::new(&base, Credentials::Token(token.clone()))
            .details(64690, "fr-FR")
            .unwrap();
        assert_eq!(details.imdb_id.as_deref(), Some("tt0780504"));
        assert_eq!(details.tagline, None, "an empty tagline is absent");
        assert_eq!(details.directors, ["Nicolas Winding Refn"]);
        assert_eq!(
            details.writers,
            ["Hossein Amini"],
            "no duplicate for two jobs"
        );
        assert_eq!(details.cast[0].role.as_deref(), Some("Driver"));
        assert_eq!(details.rating, Some(7.58));
        let head = requests.recv().unwrap();
        assert!(head.starts_with("GET /movie/64690?"), "{head}");
        assert!(head.contains("append_to_response=credits"), "{head}");
        assert!(
            head.contains(&format!("authorization: Bearer {token}"))
                || head.contains(&format!("Authorization: Bearer {token}")),
            "{head}"
        );
        assert!(!head.contains("api_key"), "{head}");
    }

    #[test]
    fn a_film_nobody_rated_has_no_rating() {
        let (base, _requests) = serve(vec![(
            200,
            "",
            r#"{"id":1,"title":"T","vote_average":0.0,"vote_count":0}"#.to_owned(),
        )]);
        let details = client(&base).details(1, "fr-FR").unwrap();
        assert_eq!((details.rating, details.votes), (None, None));
    }

    #[test]
    fn reports_a_bad_key_server_errors_and_bad_json() {
        let (base, _r) = serve(vec![(401, "", "{}".to_owned())]);
        assert!(matches!(
            client(&base).details(1, "fr-FR"),
            Err(TmdbError::InvalidKey)
        ));
        let (base, _r) = serve(vec![(500, "", "{}".to_owned())]);
        assert!(matches!(
            client(&base).details(1, "fr-FR"),
            Err(TmdbError::Status(500))
        ));
        let (base, _r) = serve(vec![(200, "", "not json".to_owned())]);
        assert!(matches!(
            client(&base).details(1, "fr-FR"),
            Err(TmdbError::Format(_))
        ));
        assert!(matches!(
            client("http://127.0.0.1:1").details(1, "fr-FR"),
            Err(TmdbError::Network(_))
        ));
    }

    #[test]
    fn retries_once_after_a_rate_limit() {
        let (base, requests) = serve(vec![
            (429, "Retry-After: 0\r\n", "{}".to_owned()),
            (200, "", DETAILS.to_owned()),
        ]);
        assert_eq!(
            client(&base).details(64690, "fr-FR").unwrap().tmdb_id,
            64690
        );
        assert_eq!(requests.iter().take(2).count(), 2);
        let (base, _r) = serve(vec![
            (429, "Retry-After: 0\r\n", "{}".to_owned()),
            (429, "Retry-After: 0\r\n", "{}".to_owned()),
        ]);
        assert!(matches!(
            client(&base).details(1, "fr-FR"),
            Err(TmdbError::RateLimited)
        ));
    }
}
