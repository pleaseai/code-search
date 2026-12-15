//! Ranking pipeline. Port of semble `ranking/`.
//!
//! Score maps are keyed by chunk **index** into a canonical `&[Chunk]` slice and
//! use [`indexmap::IndexMap`] to preserve insertion order — the Rust counterpart
//! of upstream's `dict[Chunk, float]` (whose insertion order, and thus
//! tie-breaking under Python's stable `sorted`, the upstream code relies on).

use indexmap::IndexMap;

pub mod boosting;
pub mod penalties;
pub mod signals;
pub mod weighting;

/// Candidate scores keyed by chunk index, insertion-ordered.
pub type Scores = IndexMap<usize, f64>;
