//! Indexing. Port of `src/indexing/*` (← semble `index/`).
//!
//! Phase 1 lands the pure BM25 scoring core (`sparse`). File walking, dense
//! embeddings, the content-hash cache, and on-disk persistence arrive in
//! Phase 3.

pub mod cache;
mod cache_orchestrator;
pub mod create;
pub mod dense;
pub mod file_sizes;
pub mod file_walker;
pub mod files;
pub mod grammars;
pub mod index;
pub mod lexical;
pub(crate) mod model_cache;
pub mod shimmer;
pub(crate) mod source;
pub mod sparse;
pub mod sparse_index;
pub mod types;
