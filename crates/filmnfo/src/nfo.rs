//! The Kodi movie `.nfo` document (spec 005 R3).

use std::fmt::Write as _;

/// Actors written to the file, in billing order.
const MAX_ACTORS: usize = 15;

/// One actor and the role played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastMember {
    /// The actor's name.
    pub name: String,
    /// The character, if TMDB gives one.
    pub role: Option<String>,
}

/// Everything filmnfo writes about a film.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MovieDetails {
    /// TMDB id (the default `uniqueid`).
    pub tmdb_id: u64,
    /// `IMDb` id such as `tt0780504`.
    pub imdb_id: Option<String>,
    /// Title in the requested language.
    pub title: String,
    /// Title in the film's original language.
    pub original_title: Option<String>,
    /// Plot summary.
    pub plot: Option<String>,
    /// One-line tagline.
    pub tagline: Option<String>,
    /// Length in minutes.
    pub runtime_minutes: Option<u32>,
    /// Release date, `YYYY-MM-DD`.
    pub premiered: Option<String>,
    /// TMDB average vote, out of 10.
    pub rating: Option<f64>,
    /// Number of TMDB votes.
    pub votes: Option<u64>,
    /// Genre names.
    pub genres: Vec<String>,
    /// Production country names.
    pub countries: Vec<String>,
    /// Production company names.
    pub studios: Vec<String>,
    /// Directors.
    pub directors: Vec<String>,
    /// Writers (the `credits` tag in Kodi).
    pub writers: Vec<String>,
    /// Cast in billing order.
    pub cast: Vec<CastMember>,
}

/// Escape the five XML special characters.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // Control characters other than tab and newlines are not XML.
            other if other.is_control() && !matches!(other, '\t' | '\n' | '\r') => {}
            other => escaped.push(other),
        }
    }
    escaped
}

fn tag(out: &mut String, name: &str, value: &str) {
    if !value.trim().is_empty() {
        let _ = writeln!(out, "  <{name}>{}</{name}>", escape(value.trim()));
    }
}

fn tags(out: &mut String, name: &str, values: &[String]) {
    for value in values {
        tag(out, name, value);
    }
}

impl MovieDetails {
    /// Render the Kodi XML document.
    pub fn to_nfo(&self) -> String {
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<movie>\n",
        );
        tag(&mut out, "title", &self.title);
        if let Some(original) = &self.original_title {
            tag(&mut out, "originaltitle", original);
        }
        if let Some(rating) = self.rating {
            let _ = write!(
                out,
                "  <ratings>\n    <rating name=\"themoviedb\" max=\"10\" default=\"true\">\n      <value>{rating:.1}</value>\n"
            );
            if let Some(votes) = self.votes {
                let _ = writeln!(out, "      <votes>{votes}</votes>");
            }
            out.push_str("    </rating>\n  </ratings>\n");
        }
        tag(&mut out, "plot", self.plot.as_deref().unwrap_or_default());
        tag(
            &mut out,
            "tagline",
            self.tagline.as_deref().unwrap_or_default(),
        );
        if let Some(minutes) = self.runtime_minutes.filter(|minutes| *minutes > 0) {
            let _ = writeln!(out, "  <runtime>{minutes}</runtime>");
        }
        tag(
            &mut out,
            "premiered",
            self.premiered.as_deref().unwrap_or_default(),
        );
        tags(&mut out, "genre", &self.genres);
        tags(&mut out, "country", &self.countries);
        tags(&mut out, "studio", &self.studios);
        tags(&mut out, "director", &self.directors);
        tags(&mut out, "credits", &self.writers);
        let _ = writeln!(
            out,
            "  <uniqueid type=\"tmdb\" default=\"true\">{}</uniqueid>",
            self.tmdb_id
        );
        if let Some(imdb) = &self.imdb_id {
            let _ = writeln!(out, "  <uniqueid type=\"imdb\">{}</uniqueid>", escape(imdb));
        }
        for (order, member) in self.cast.iter().take(MAX_ACTORS).enumerate() {
            out.push_str("  <actor>\n");
            let _ = writeln!(out, "    <name>{}</name>", escape(&member.name));
            if let Some(role) = member
                .role
                .as_deref()
                .filter(|role| !role.trim().is_empty())
            {
                let _ = writeln!(out, "    <role>{}</role>", escape(role.trim()));
            }
            let _ = writeln!(out, "    <order>{order}</order>");
            out.push_str("  </actor>\n");
        }
        out.push_str("</movie>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> MovieDetails {
        MovieDetails {
            tmdb_id: 64690,
            imdb_id: Some("tt0780504".to_owned()),
            title: "Drive".to_owned(),
            original_title: Some("Drive".to_owned()),
            plot: Some("A Hollywood stuntman & getaway driver.".to_owned()),
            runtime_minutes: Some(100),
            premiered: Some("2011-09-15".to_owned()),
            rating: Some(7.58),
            votes: Some(12_000),
            genres: vec!["Drama".to_owned(), "Crime".to_owned()],
            directors: vec!["Nicolas Winding Refn".to_owned()],
            cast: vec![CastMember {
                name: "Ryan Gosling".to_owned(),
                role: Some("Driver".to_owned()),
            }],
            ..MovieDetails::default()
        }
    }

    #[test]
    fn writes_the_ids_ratings_and_cast() {
        let xml = sample().to_nfo();
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\""));
        assert!(xml.contains("<uniqueid type=\"tmdb\" default=\"true\">64690</uniqueid>"));
        assert!(xml.contains("<uniqueid type=\"imdb\">tt0780504</uniqueid>"));
        assert!(xml.contains("<rating name=\"themoviedb\" max=\"10\" default=\"true\">"));
        assert!(xml.contains("<value>7.6</value>"));
        assert!(xml.contains("<votes>12000</votes>"));
        assert!(xml.contains("<runtime>100</runtime>"));
        assert!(xml.contains("<genre>Drama</genre>\n  <genre>Crime</genre>"));
        assert!(
            xml.contains(
                "<name>Ryan Gosling</name>\n    <role>Driver</role>\n    <order>0</order>"
            )
        );
        assert!(xml.ends_with("</movie>\n"));
    }

    #[test]
    fn escapes_special_characters() {
        let xml = sample().to_nfo();
        assert!(xml.contains("stuntman &amp; getaway"));
        let tricky = MovieDetails {
            title: "<b>\"Q\" & 'A'</b>".to_owned(),
            ..MovieDetails::default()
        };
        assert!(
            tricky
                .to_nfo()
                .contains("&lt;b&gt;&quot;Q&quot; &amp; &apos;A&apos;&lt;/b&gt;")
        );
    }

    #[test]
    fn omits_absent_fields_instead_of_writing_empty_tags() {
        let xml = MovieDetails {
            tmdb_id: 1,
            title: "T".to_owned(),
            plot: Some("   ".to_owned()),
            runtime_minutes: Some(0),
            ..MovieDetails::default()
        }
        .to_nfo();
        for absent in [
            "<plot>",
            "<tagline>",
            "<runtime>",
            "<ratings>",
            "imdb",
            "<actor>",
            "<premiered>",
        ] {
            assert!(!xml.contains(absent), "{absent} should be absent in {xml}");
        }
    }

    #[test]
    fn writes_at_most_fifteen_actors_and_drops_control_characters() {
        let cast = (0..20)
            .map(|index| CastMember {
                name: format!("Actor {index}\u{7}"),
                role: None,
            })
            .collect();
        let xml = MovieDetails {
            tmdb_id: 1,
            title: "T".to_owned(),
            cast,
            ..MovieDetails::default()
        }
        .to_nfo();
        assert_eq!(xml.matches("<actor>").count(), 15);
        assert!(xml.contains("<name>Actor 14</name>"));
        assert!(!xml.contains('\u{7}'));
    }
}
