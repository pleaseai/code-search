//! Chunking. Port of semble `chunking/`.
//!
//! `core` holds the AST/line chunking algorithm (generic over [`core::AstNode`]);
//! `source` is the public entry point producing [`crate::types::Chunk`] values.

pub mod core;
mod cpp_header;
mod cpp_signature;
mod graph;
pub mod source;
