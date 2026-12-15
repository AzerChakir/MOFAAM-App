//! MOFAAM shared core.
//!
//! Pure decision logic plus storage. It never calls the OS directly (apart
//! from SQLite file access), so every platform adapter can reuse it and it is
//! fully unit-testable. Time comes through the [`clock::Clock`] trait.

pub mod api;
pub mod clock;
pub mod domain;
pub mod engine;
pub mod stats;
pub mod storage;
pub mod text;
