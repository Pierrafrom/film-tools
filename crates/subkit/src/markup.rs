//! Formatting tags inside cue text: HTML-like (`<i>`, `<font color=…>`) and
//! ASS overrides (`{\an8}`), which SRT players also accept.

/// A tag found in cue text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tag<'text> {
    /// `<name …>`: opens `name`; `raw` is the whole tag, kept to reopen it.
    Open {
        /// Lower-case tag name (`i`, `b`, `u`, `font`).
        name: String,
        /// The tag as written.
        raw: &'text str,
    },
    /// `</name>`.
    Close {
        /// Lower-case tag name.
        name: String,
    },
    /// Any other tag (ASS override, self-closing): kept, never balanced.
    Other,
}

/// A piece of cue text: either visible text or one tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment<'text> {
    /// Characters the viewer sees.
    Text(&'text str),
    /// A formatting tag.
    Tag(&'text str, Tag<'text>),
}

fn classify(raw: &str) -> Tag<'_> {
    if !raw.starts_with('<') {
        return Tag::Other;
    }
    let inner = raw.trim_start_matches('<').trim_end_matches('>').trim();
    if let Some(closed) = inner.strip_prefix('/') {
        return Tag::Close {
            name: closed.trim().to_ascii_lowercase(),
        };
    }
    if inner.ends_with('/') {
        return Tag::Other;
    }
    let name: String = inner
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    if name.is_empty() {
        Tag::Other
    } else {
        Tag::Open { name, raw }
    }
}

/// Split cue text into visible text and tags, in order.
///
/// A `<` or `{` with no closing `>`/`}` is plain text.
pub fn segments(text: &str) -> Vec<Segment<'_>> {
    let mut result = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let next_tag = rest.char_indices().find_map(|(index, character)| {
            let closing = match character {
                '<' => '>',
                '{' => '}',
                _ => return None,
            };
            rest[index..]
                .find(closing)
                .map(|length| (index, index + length + 1))
        });
        let Some((start, end)) = next_tag else {
            result.push(Segment::Text(rest));
            break;
        };
        if start > 0 {
            result.push(Segment::Text(&rest[..start]));
        }
        let raw = &rest[start..end];
        result.push(Segment::Tag(raw, classify(raw)));
        rest = &rest[end..];
    }
    result
}

/// Return the text without its tags.
pub fn strip_tags(text: &str) -> String {
    segments(text)
        .into_iter()
        .filter_map(|segment| match segment {
            Segment::Text(visible) => Some(visible),
            Segment::Tag(..) => None,
        })
        .collect()
}

/// Return the number of characters shown by `lines`, line breaks excluded.
pub fn visible_length(lines: &[String]) -> usize {
    lines
        .iter()
        .map(|line| strip_tags(line).chars().count())
        .sum()
}

/// Return the leading tags of `text` and the rest of it.
pub fn split_leading_tags(text: &str) -> (&str, &str) {
    let mut end = 0;
    for segment in segments(text) {
        match segment {
            Segment::Tag(raw, _) => end += raw.len(),
            Segment::Text(_) => break,
        }
    }
    text.split_at(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_and_ass_tags() {
        assert_eq!(
            strip_tags("{\\an8}<i>Salut</i> <font color=\"red\">toi</font>"),
            "Salut toi"
        );
    }

    #[test]
    fn keeps_unclosed_brackets_as_text() {
        assert_eq!(strip_tags("3 < 4 et {rien"), "3 < 4 et {rien");
    }

    #[test]
    fn classifies_tags() {
        let found: Vec<Tag<'_>> = segments("<i><FONT color=red></font><br/>{\\i1}")
            .into_iter()
            .filter_map(|segment| match segment {
                Segment::Tag(_, tag) => Some(tag),
                Segment::Text(_) => None,
            })
            .collect();
        assert_eq!(
            found,
            vec![
                Tag::Open {
                    name: "i".into(),
                    raw: "<i>"
                },
                Tag::Open {
                    name: "font".into(),
                    raw: "<FONT color=red>"
                },
                Tag::Close {
                    name: "font".into()
                },
                Tag::Other,
                Tag::Other,
            ]
        );
    }

    #[test]
    fn splits_leading_tags() {
        assert_eq!(
            split_leading_tags("<i>{\\an8}- Oui"),
            ("<i>{\\an8}", "- Oui")
        );
        assert_eq!(split_leading_tags("Non"), ("", "Non"));
    }
}
