//! Row bookkeeping for incremental rebuilds: moving an unchanged file's
//! previous rows out, and embedding the fresh ones in one batch.

use crate::indexing::dense::{embed_chunk_refs, Model, SelectableBasicBackend};
use crate::indexing::types::FileManifestEntry;
use crate::types::Chunk;

/// Move an unchanged file's previous chunk + vector rows out, or `None` when
/// the file is new, changed, or its manifest range is out of bounds. Each row
/// is taken at most once because a validated manifest's ranges never overlap.
pub(super) fn take_previous_rows(
    entry: Option<&FileManifestEntry>,
    hash: &str,
    previous_chunks: &mut [Option<Chunk>],
    previous_vectors: &mut [Option<Vec<f32>>],
) -> Option<(Vec<Chunk>, Vec<Vec<f32>>)> {
    let entry = entry?;
    if entry.hash != hash
        || entry.end() > previous_chunks.len()
        || entry.end() > previous_vectors.len()
    {
        return None;
    }
    let rows: Option<Vec<Chunk>> = previous_chunks[entry.start..entry.end()]
        .iter_mut()
        .map(Option::take)
        .collect();
    let vecs: Option<Vec<Vec<f32>>> = previous_vectors[entry.start..entry.end()]
        .iter_mut()
        .map(Option::take)
        .collect();
    rows.zip(vecs)
}

/// Fill the `None` holes left for freshly chunked files with one batched embed
/// — the tokenizer parallelises per batch, so a call per file would serialise a
/// cold build. Fresh rows are normalised through the backend so they match the
/// reused (already-normalised) rows.
pub(super) fn embed_fresh_rows(
    model: &Model,
    chunks: &[Chunk],
    fresh_rows: &[usize],
    mut vectors: Vec<Option<Vec<f32>>>,
) -> Result<Vec<Vec<f32>>, String> {
    let fresh_chunks: Vec<&Chunk> = fresh_rows.iter().map(|&i| &chunks[i]).collect();
    let fresh_vectors =
        SelectableBasicBackend::from_vectors(embed_chunk_refs(model, &fresh_chunks))?.vectors;
    if fresh_vectors.len() != fresh_rows.len() {
        return Err("Embedder returned the wrong number of rows".to_string());
    }
    for (&row, vector) in fresh_rows.iter().zip(fresh_vectors) {
        vectors[row] = Some(vector);
    }
    let vectors: Option<Vec<Vec<f32>>> = vectors.into_iter().collect();
    vectors.ok_or_else(|| "Internal error: an embedding row was left unfilled".to_string())
}
