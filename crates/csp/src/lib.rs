//! `csp` — hybrid code-search core library.
//!
//! Rust port of MinishLab/semble (see ADR-0003). This crate is the **library
//! seam**: the core that both the `csp` binary and the napi SDK
//! (`crates/csp-node`, published as `@pleaseai/csp-sdk`) bind.

pub mod chunking;
pub mod graph;
pub mod indexing;
pub mod mcp;
pub mod ranking;
pub mod search;
pub mod shape;
pub mod stats;
pub mod tokens;
pub mod types;
pub mod utils;
