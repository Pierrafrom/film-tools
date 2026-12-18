//! filmdash: a terminal dashboard of the film library (spec
//! `docs/specs/004-filmdash`).
//!
//! [`library`] scans the films from one [`size_tree`] walk, [`media`] adds
//! ffprobe facts, [`subtitles`] the French subtitle state, [`app`] holds the
//! dashboard state and [`ui`] draws it.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod app;
pub mod library;
pub mod media;
pub mod size_tree;
pub mod subtitles;
pub mod ui;

mod cli;

pub use cli::run;
