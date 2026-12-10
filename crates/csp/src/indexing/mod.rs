//! Indexing. Port of semble `index/`.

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
pub mod source;
pub mod sparse;
pub mod sparse_index;
pub mod types;
