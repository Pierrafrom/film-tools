//! film-watch: watch the film library and run organize-films on new
//! downloads once they stop changing (spec `docs/specs/003-film-watch`).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod entry;
pub mod notifier;
pub mod probe;
pub mod runner;
pub mod service;
pub mod tracker;
