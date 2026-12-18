//! filmnfo: write Kodi `.nfo` files for a film library from TMDB (spec
//! `docs/specs/005-filmnfo`).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod cli;
pub mod matching;
pub mod nfo;
pub mod plan;
pub mod scan;
pub mod tmdb;

pub use cli::run;
