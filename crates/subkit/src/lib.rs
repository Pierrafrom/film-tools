//! Check and fix SRT subtitles: encoding repair, dialogue split, lint, shift
//! and stretch.
//!
//! The library holds every operation; the `subkit` binary is a thin
//! command-line layer over it (see [`run`]). Typical flow: [`decode::decode`]
//! the bytes, optionally [`repair::repair`] the text, [`srt::parse`] it,
//! transform the cues ([`split`], [`timing`]), then [`srt::write`] them.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod check;
mod cli;
pub mod cue;
pub mod decode;
mod markup;
pub mod output;
pub mod repair;
pub mod split;
pub mod srt;
pub mod timestamp;
pub mod timing;

pub use cli::run;
