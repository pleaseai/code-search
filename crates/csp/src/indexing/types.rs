//! Incremental-reindex types. Port of semble `index/types.py` (upstream #225).
//!
//! Upstream keys the per-file manifest on `mtime_ns`; csp keys it on a
//! per-file content hash instead, matching the whole-tree content-hash oracle
//! `cache_orchestrator` already uses (see ADR-0005).

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::graph::FileGraphs;
use crate::indexing::lexical::LexicalIndex;
use crate::types::Chunk;

/// Stable sparse-index document id for a file chunk: `"{indexed_path}:{slot}"`.
pub fn make_chunk_id(indexed_path: &str, slot: usize) -> String {
    format!("{indexed_path}:{slot}")
}

/// A file's content hash and its chunk range within the global chunk list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileManifestEntry {
    /// sha256 (hex) of the file bytes at index time.
    pub hash: String,
    /// Index of the file's first chunk in the global chunk list.
    pub start: usize,
    /// Number of chunks produced for the file (may be 0).
    pub count: usize,
    /// The language whose grammar could not be loaded when the file was
    /// chunked, so it was line-chunked instead (or, for a `.h` file holding
    /// C++, `cpp`: it kept its C graph). An incremental rebuild
    /// re-chunks the file once that grammar loads without network access,
    /// even when its bytes are unchanged (see `indexing::grammars`).
    #[serde(
        default,
        rename = "missingGrammar",
        skip_serializing_if = "Option::is_none"
    )]
    pub missing_grammar: Option<String>,
    /// The file's size in bytes at index time (upstream `st_size`), for the
    /// `file_chars` side of token-savings telemetry (#93). Absent in an index
    /// written before sizes were persisted; such a file reports 0. An index
    /// built before the unit changed to bytes holds UTF-16 lengths until its
    /// next rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chars: Option<u64>,
}

impl FileManifestEntry {
    /// Exclusive end of the chunk range. Saturating: a corrupt on-disk manifest
    /// must fail the range checks, not overflow (and then panic on a reversed
    /// slice range in a release build).
    pub fn end(&self) -> usize {
        self.start.saturating_add(self.count)
    }
}

/// Per-file manifest keyed by the indexed (display-root-relative) path.
pub type FileManifest = BTreeMap<String, FileManifestEntry>;

/// A previously built index, loaded for reuse during incremental reindexing.
#[derive(Debug)]
pub struct PreviousIndex {
    pub chunks: Vec<Chunk>,
    /// L2-normalised rows, aligned with `chunks`.
    pub vectors: Vec<Vec<f32>>,
    pub files: FileManifest,
    pub sparse_index: LexicalIndex,
    /// Per-file call-graph facts (#132), reused for unchanged files.
    pub graph: FileGraphs,
}

impl PreviousIndex {
    /// Assemble a `PreviousIndex`, verifying that chunks, vectors, the file
    /// manifest, and the sparse document order all describe the same layout
    /// (mirrors the alignment checks in upstream `load_previous_for_incremental`).
    pub fn try_new(
        chunks: Vec<Chunk>,
        vectors: Vec<Vec<f32>>,
        files: FileManifest,
        sparse_index: LexicalIndex,
        graph: FileGraphs,
    ) -> Result<Self, String> {
        let chunk_count = chunks.len();
        if chunk_count != vectors.len() || chunk_count != sparse_index.doc_order().len() {
            return Err("Persisted index components have inconsistent document counts".into());
        }
        if files.is_empty() {
            return Err("Persisted index has no file manifest".into());
        }
        validate_layout(&chunks, &files, sparse_index.doc_order())?;
        validate_graph_keys(&files, &graph)?;

        Ok(Self {
            chunks,
            vectors,
            files,
            sparse_index,
            graph,
        })
    }
}

/// Check that a persisted index's chunks, file manifest, and sparse document
/// order describe one layout. Shared by [`PreviousIndex::try_new`] and
/// `CspIndex::load_from_disk`; callers check the component counts first.
///
/// Every index: each file's chunks form one contiguous run, in non-decreasing
/// `start_line` order. When `files` is non-empty it must also tile the chunk
/// list exactly, each range must hold only its file's chunks, and `doc_order`
/// must equal the [`make_chunk_id`] ids the manifest implies. An empty manifest
/// (a hand-assembled index) skips the manifest and id checks.
pub(crate) fn validate_layout(
    chunks: &[Chunk],
    files: &FileManifest,
    doc_order: &[String],
) -> Result<(), String> {
    if !files.is_empty() {
        validate_manifest(chunks, files, doc_order)?;
    }
    validate_chunk_order(chunks)
}

fn validate_manifest(
    chunks: &[Chunk],
    files: &FileManifest,
    doc_order: &[String],
) -> Result<(), String> {
    let chunk_count = chunks.len();
    // Entries must tile [0, chunk_count) exactly, in ascending `start` order.
    // A file that produced no chunks shares its `start` with the next file
    // that did, so ties are broken by `count` to place the empty entries
    // first — `files` is path-keyed and path order is not walk order
    // (`pkg.ts` sorts before `pkg/z.ts`, but `pkg/` is walked first).
    let mut entries: Vec<(&String, &FileManifestEntry)> = files.iter().collect();
    entries.sort_by_key(|(_, entry)| (entry.start, entry.count));
    let mut expected_ids: Vec<String> = Vec::with_capacity(chunk_count);
    let mut next_start = 0usize;
    for (indexed_path, entry) in entries {
        if entry.start != next_start || entry.end() > chunk_count {
            return Err(format!(
                "File manifest entry for {indexed_path} does not tile the chunk list"
            ));
        }
        if chunks[entry.start..entry.end()]
            .iter()
            .any(|chunk| chunk.file_path != *indexed_path)
        {
            return Err(format!(
                "Chunks in the range recorded for {indexed_path} belong to another file"
            ));
        }
        expected_ids.extend((0..entry.count).map(|slot| make_chunk_id(indexed_path, slot)));
        next_start = entry.end();
    }
    if next_start != chunk_count {
        return Err("File manifest does not cover every chunk".into());
    }
    if doc_order != expected_ids.as_slice() {
        return Err("Sparse document order does not match the file manifest".into());
    }
    Ok(())
}

/// Every file with graph facts must be in a non-empty file manifest: facts
/// for a file the index does not hold would resolve edges to nothing.
pub(crate) fn validate_graph_keys(files: &FileManifest, graph: &FileGraphs) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    match graph.keys().find(|path| !files.contains_key(*path)) {
        Some(path) => Err(format!(
            "Graph facts recorded for {path}, which is not indexed"
        )),
        None => Ok(()),
    }
}

/// Each file's chunks are one contiguous run with non-decreasing `start_line`,
/// as every index build emits them (walk order, then chunk order).
fn validate_chunk_order(chunks: &[Chunk]) -> Result<(), String> {
    let mut finished: HashSet<&str> = HashSet::new();
    for pair in chunks.windows(2) {
        let (prev, next) = (&pair[0], &pair[1]);
        if prev.file_path == next.file_path {
            if next.start_line < prev.start_line {
                return Err(format!(
                    "Chunks of {} are out of line order (line {} follows line {})",
                    next.file_path, next.start_line, prev.start_line
                ));
            }
            continue;
        }
        finished.insert(&prev.file_path);
        if finished.contains(next.file_path.as_str()) {
            return Err(format!(
                "Chunks of {} are not contiguous in the chunk list",
                next.file_path
            ));
        }
    }
    Ok(())
}
