//! Turn subtitle bytes into text, in the encodings French subtitles actually use.

use std::fmt;

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use serde::Serialize;

/// The encoding a subtitle file was read as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceEncoding {
    /// UTF-8 without byte order mark.
    Utf8,
    /// UTF-8 with a byte order mark.
    Utf8Bom,
    /// UTF-16 little endian, with its byte order mark.
    Utf16Le,
    /// UTF-16 big endian, with its byte order mark.
    Utf16Be,
    /// Windows-1252, the fallback for anything that is not valid UTF-8.
    Windows1252,
}

impl SourceEncoding {
    /// Tell whether the file was already UTF-8 (with or without BOM).
    pub const fn is_utf8(self) -> bool {
        matches!(self, Self::Utf8 | Self::Utf8Bom)
    }
}

impl fmt::Display for SourceEncoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        })
    }
}

/// Decoded subtitle text and the encoding it was read as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    /// The text, BOM removed.
    pub text: String,
    /// How the bytes were read.
    pub encoding: SourceEncoding,
}

fn encoding_of_bom(encoding: &'static Encoding) -> SourceEncoding {
    if encoding == UTF_8 {
        SourceEncoding::Utf8Bom
    } else if encoding == encoding_rs::UTF_16LE {
        SourceEncoding::Utf16Le
    } else {
        SourceEncoding::Utf16Be
    }
}

/// Decode subtitle bytes.
///
/// A byte order mark decides (UTF-8, UTF-16 LE/BE); otherwise valid UTF-8
/// is UTF-8, and anything else is Windows-1252, which never fails: every
/// byte maps to a character (the five unassigned ones to C1 controls, as
/// the WHATWG Encoding Standard specifies). Statistical detection is not
/// used: detectors confuse Windows-1252 with other code pages on short
/// French texts.
///
/// # Examples
///
/// ```
/// use subkit::decode::{decode, SourceEncoding};
///
/// let decoded = decode(b"c\x9cur");
/// assert_eq!(decoded.text, "cœur");
/// assert_eq!(decoded.encoding, SourceEncoding::Windows1252);
/// ```
pub fn decode(bytes: &[u8]) -> Decoded {
    if let Some((encoding, bom_length)) = Encoding::for_bom(bytes) {
        let (text, _) = encoding.decode_without_bom_handling(&bytes[bom_length..]);
        return Decoded {
            text: text.into_owned(),
            encoding: encoding_of_bom(encoding),
        };
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Decoded {
            text: text.to_owned(),
            encoding: SourceEncoding::Utf8,
        },
        Err(_) => Decoded {
            text: WINDOWS_1252
                .decode_without_bom_handling(bytes)
                .0
                .into_owned(),
            encoding: SourceEncoding::Windows1252,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_plain_utf8() {
        let decoded = decode("cœur".as_bytes());
        assert_eq!(
            decoded,
            Decoded {
                text: "cœur".into(),
                encoding: SourceEncoding::Utf8
            }
        );
    }

    #[test]
    fn strips_utf8_bom() {
        let decoded = decode(b"\xef\xbb\xbfoui");
        assert_eq!(decoded.text, "oui");
        assert_eq!(decoded.encoding, SourceEncoding::Utf8Bom);
    }

    #[test]
    fn reads_utf16_with_bom() {
        let little: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain("été".encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let big: Vec<u8> = [0xfe, 0xff]
            .into_iter()
            .chain("été".encode_utf16().flat_map(u16::to_be_bytes))
            .collect();
        assert_eq!(decode(&little).text, "été");
        assert_eq!(decode(&little).encoding, SourceEncoding::Utf16Le);
        assert_eq!(decode(&big).encoding, SourceEncoding::Utf16Be);
    }

    #[test]
    fn falls_back_to_windows_1252() {
        let decoded = decode(b"\xe9t\xe9 \x85");
        assert_eq!(decoded.text, "été …");
        assert!(!decoded.encoding.is_utf8());
    }

    #[test]
    fn keeps_unassigned_bytes_as_c1_controls() {
        assert_eq!(decode(b"a\x81\xe9").text, "a\u{81}é");
    }
}
