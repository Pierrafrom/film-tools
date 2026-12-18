//! film-watch: watch the film library and run organize-films on new
//! downloads once they stop changing (spec `docs/specs/003-film-watch`).
//!
//! [`service::Service`] holds the logic, free of threads and real time;
//! [`watcher::watch`] feeds it filesystem events and clock ticks.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod autostart;
pub mod entry;
pub mod logging;
pub mod notifier;
pub mod paths;
pub mod probe;
pub mod runner;
pub mod service;
pub mod tracker;
pub mod watcher;

mod cli;

pub use cli::{run, run_service};
