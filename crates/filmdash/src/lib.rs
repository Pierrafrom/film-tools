//! filmdash: a terminal dashboard of the film library (spec
//! `docs/specs/004-filmdash`).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod library;
pub mod media;
pub mod size_tree;
pub mod subtitles;
