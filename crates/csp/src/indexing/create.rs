//! Index orchestration. Port of semble `index/create.py` (incremental reuse
//! from upstream #225).
//!
//! Walks files matching the resolved extensions, chunks them, enriches and
//! encodes text for the sparse retriever (Shimmer, or the BM25 fallback),
//! embeds the chunks, and returns the populated
//! sparse/dense indexes alongside the chunk list and a per-file manifest.
//! When a [`PreviousIndex`] is supplied, files whose content hash is unchanged
//! reuse their previous chunks, vector rows, and sparse postings; only changed
//! files are re-chunked and re-embedded, and deleted files' postings are
//! dropped.
//!
//! Per-file work that touches no shared state — read, hash, and (for changed
//! files) chunk + sparse encode — runs on a rayon pool in bounded batches
//! (upstream #295). The results are applied serially in walk order, so chunks,
//! the manifest, and sparse document order are identical to a serial build.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::chunking::source::chunk_source_detailed;
use crate::graph::{FileGraph, FileGraphs};
use crate::indexing::cache::sha256_hex;
use crate::indexing::dense::{Model, SelectableBasicBackend};
use crate::indexing::file_walker::walk_files;
use crate::indexing::files::{
    detect_language, get_extensions, get_max_file_bytes, DEFAULT_MAX_FILE_BYTES,
};
use crate::indexing::grammars::{files_to_rechunk, grammar_available_offline};
use crate::indexing::lexical::{load_retriever, LexicalDoc, LexicalIndex, Retriever};
use crate::indexing::sparse::enrich_for_sparse;
use crate::indexing::types::{make_chunk_id, FileManifest, FileManifestEntry, PreviousIndex};
use crate::types::{Chunk, ContentType};

mod diagnostics;
mod rows;
mod workers;

use diagnostics::escape_control;
pub(crate) use diagnostics::skipped_large_warning;
use rows::{embed_fresh_rows, take_previous_rows};
use workers::index_pool;
#[cfg(test)]
use workers::parse_index_workers;
pub use workers::{get_index_workers, INDEX_WORKERS_ENV};

/// 1 MB max file size to read and index.
#[deprecated(
    since = "0.1.10",
    note = "use `indexing::files::DEFAULT_MAX_FILE_BYTES` or `get_max_file_bytes()` \
            (the limit is now overridable via `CSP_MAX_FILE_BYTES`)"
)]
pub const MAX_FILE_BYTES: u64 = DEFAULT_MAX_FILE_BYTES;

/// Files prepared in parallel per batch, bounding how many files' bytes and
/// chunks are held in memory at once (upstream's 256 in flight).
const INDEX_BATCH_SIZE: usize = 256;

/// Options for [`create_index_from_path`].
pub struct CreateIndexOptions<'a> {
    pub model: &'a Model,
    /// Sparse retriever for the lexical leg. `None` uses
    /// `indexing::lexical::load_retriever` (Shimmer, or the BM25 fallback).
    pub retriever: Option<&'a Retriever>,
    /// Extra extensions appended to those resolved from `content`.
    pub extensions: Option<Vec<String>>,
    /// Content selection (defaults to code-only, matching semble `_DEFAULT_CONTENT`).
    pub content: Option<Vec<ContentType>>,
    /// When set, chunk file paths are stored relative to this root.
    pub display_root: Option<PathBuf>,
    /// Max file size (bytes) to read and index; larger files are skipped with a
    /// warning. `None` resolves `CSP_MAX_FILE_BYTES` (default 1 MB) via
    /// [`get_max_file_bytes`].
    pub max_file_bytes: Option<u64>,
    /// Worker threads for the per-file read / hash / chunk / encode phase.
    /// `Some(1)` runs serially on the calling thread; `Some(0)` uses rayon's
    /// default. `None` resolves `CSP_INDEX_WORKERS` via [`get_index_workers`].
    /// The output is identical for every worker count.
    pub index_workers: Option<usize>,
}

impl<'a> CreateIndexOptions<'a> {
    /// Options for `model` with every other field at its default: code-only
    /// content, no extra extensions, chunk paths as walked, and the size limit
    /// resolved from `CSP_MAX_FILE_BYTES`. Prefer
    /// `CreateIndexOptions { extensions: .., ..CreateIndexOptions::new(model) }`
    /// over a bare struct literal so a future option field does not break
    /// callers.
    pub fn new(model: &'a Model) -> Self {
        Self {
            model,
            retriever: None,
            extensions: None,
            content: None,
            display_root: None,
            max_file_bytes: None,
            index_workers: None,
        }
    }
}

/// Result of [`create_index_from_path`].
#[derive(Debug)]
pub struct CreateIndexResult {
    pub sparse_index: LexicalIndex,
    pub semantic_index: SelectableBasicBackend,
    pub chunks: Vec<Chunk>,
    /// Per-file content hash + chunk range, for the next incremental reindex.
    pub files: FileManifest,
    /// Per-file call-graph facts (#132), keyed like `files`.
    pub graph: FileGraphs,
}

/// Replace a file's sparse postings: remove its old slots (if any), then add
/// its new ones from each chunk's precomputed sparse document.
fn reindex_file(
    sparse_index: &mut LexicalIndex,
    indexed_path: &str,
    chunk_docs: Vec<LexicalDoc>,
    previous_entry: Option<&FileManifestEntry>,
) -> Result<(), String> {
    if let Some(entry) = previous_entry {
        for slot in 0..entry.count {
            sparse_index.remove_document(&make_chunk_id(indexed_path, slot));
        }
    }
    for (slot, doc) in chunk_docs.into_iter().enumerate() {
        sparse_index.add_document(&make_chunk_id(indexed_path, slot), doc)?;
    }
    Ok(())
}

/// A file's chunks plus each chunk's encoded sparse document.
struct FreshChunks {
    chunks: Vec<Chunk>,
    docs: Vec<LexicalDoc>,
    /// The grammar that could not be loaded, when the file fell back to lines.
    missing_grammar: Option<String>,
    /// The file's call-graph facts, when its definitions were extracted.
    graph: Option<FileGraph>,
}

/// Chunk a file and encode every chunk for the sparse retriever. Lossy UTF-8
/// decode (invalid bytes → U+FFFD): only an IO error skips a file, never an
/// encoding error.
fn chunk_and_encode(
    bytes: &[u8],
    indexed_path: &str,
    language: Option<&str>,
    retriever: &Retriever,
) -> FreshChunks {
    let source = String::from_utf8_lossy(bytes);
    let chunked = chunk_source_detailed(&source, indexed_path, language);
    let docs = chunked
        .chunks
        .iter()
        .map(|chunk| retriever.encode_document(&enrich_for_sparse(chunk)))
        .collect();
    FreshChunks {
        chunks: chunked.chunks,
        docs,
        missing_grammar: chunked.missing_grammar,
        graph: chunked.graph,
    }
}

/// The outcome of the parallel per-file phase.
enum Prepared {
    /// Metadata or read failed: skipped silently.
    Unreadable,
    /// Over `max_file_bytes`; carries the display path for the warning.
    TooLarge(String),
    Ready(Box<PreparedFile>),
}

struct PreparedFile {
    indexed_path: String,
    language: Option<&'static str>,
    hash: String,
    /// The file's size in bytes, recorded in its manifest entry.
    chars: u64,
    payload: Payload,
}

enum Payload {
    /// The hash matches the previous index and its manifest range is in
    /// bounds, so its rows will be reused. The bytes are dropped; the serial
    /// phase re-reads the file in the unexpected case that reuse still fails.
    Unchanged,
    /// New or changed: already chunked and encoded.
    Fresh(FreshChunks),
}

/// What [`prepare_file`] needs to predict reuse: the previous manifest, how
/// many chunk + vector rows it can still hand out, and the line-chunked files
/// whose grammar now loads (re-chunked even though their bytes are unchanged).
struct PreviousLayout<'a> {
    files: &'a FileManifest,
    rows: usize,
    rechunk: &'a HashSet<String>,
}

/// Read, hash, and — unless the previous index has the same content — chunk
/// and encode one file. Touches no shared state, so it runs on any thread.
fn prepare_file(
    file_path: &Path,
    display_root: Option<&Path>,
    max_file_bytes: u64,
    previous: &PreviousLayout,
    retriever: &Retriever,
) -> Prepared {
    let size = match std::fs::metadata(file_path) {
        Ok(meta) => meta.len(),
        Err(_) => return Prepared::Unreadable,
    };
    if size > max_file_bytes {
        return Prepared::TooLarge(display_path(file_path, display_root));
    }
    let Ok(bytes) = std::fs::read(file_path) else {
        return Prepared::Unreadable;
    };
    let hash = sha256_hex(&bytes);
    // Raw byte length, like upstream `_compute_file_sizes` (`st_size`). Every
    // file, reused or not, so a partial reindex refreshes sizes an older index
    // never recorded.
    let chars = bytes.len() as u64;
    let indexed_path = display_path(file_path, display_root);
    let language = detect_language(&file_path.to_string_lossy());
    let unchanged = !previous.rechunk.contains(&indexed_path)
        && previous
            .files
            .get(&indexed_path)
            .is_some_and(|entry| entry.hash == hash && entry.end() <= previous.rows);
    let payload = if unchanged {
        Payload::Unchanged
    } else {
        Payload::Fresh(chunk_and_encode(&bytes, &indexed_path, language, retriever))
    };
    Prepared::Ready(Box::new(PreparedFile {
        indexed_path,
        language,
        hash,
        chars,
        payload,
    }))
}

/// Split a previous index into the parts the rebuild consumes: its sparse
/// index is mutated in place, and its chunk / vector rows are wrapped in `Option` so
/// unchanged files can move them out without copying.
type PreviousParts = (
    LexicalIndex,
    FileManifest,
    Vec<Option<Chunk>>,
    Vec<Option<Vec<f32>>>,
    FileGraphs,
);

/// A previous index built by another retriever or Shimmer model is discarded
/// (a full rebuild), since its postings can't be mixed with the new ones.
fn open_previous(previous: Option<PreviousIndex>, retriever: &Retriever) -> PreviousParts {
    let previous = previous.filter(|prev| retriever.matches(&prev.sparse_index));
    match previous {
        Some(prev) => (
            prev.sparse_index,
            prev.files,
            prev.chunks.into_iter().map(Some).collect(),
            prev.vectors.into_iter().map(Some).collect(),
            prev.graph,
        ),
        None => (
            retriever.empty_index(),
            FileManifest::new(),
            Vec::new(),
            Vec::new(),
            FileGraphs::new(),
        ),
    }
}

/// The path a file is indexed under: relative to `display_root` when set.
fn display_path(file_path: &Path, display_root: Option<&Path>) -> String {
    match display_root {
        Some(root) => file_path
            .strip_prefix(root)
            .unwrap_or(file_path)
            .to_string_lossy()
            .into_owned(),
        None => file_path.to_string_lossy().into_owned(),
    }
}

/// Create an index from a resolved directory, optionally reusing a previous
/// index's unchanged files. Errors when no chunks are produced.
///
/// A file the previous index line-chunked because its grammar could not be
/// loaded is re-chunked when that grammar now loads without network access
/// (checked once per language, before the walk); otherwise it is reused.
pub fn create_index_from_path(
    path: &Path,
    options: &CreateIndexOptions,
    previous: Option<PreviousIndex>,
) -> Result<CreateIndexResult, String> {
    create_index_with_grammars(path, options, previous, &grammar_available_offline)
}

/// [`create_index_from_path`] with an injectable offline grammar check.
fn create_index_with_grammars(
    path: &Path,
    options: &CreateIndexOptions,
    previous: Option<PreviousIndex>,
    grammar_available: &dyn Fn(&str) -> bool,
) -> Result<CreateIndexResult, String> {
    let content = options
        .content
        .clone()
        .unwrap_or_else(|| vec![ContentType::Code]);
    let resolved = get_extensions(&content, options.extensions.as_deref());
    let ext_refs: Vec<&str> = resolved.iter().map(String::as_str).collect();
    let max_file_bytes = options.max_file_bytes.unwrap_or_else(get_max_file_bytes);

    let loaded;
    let retriever = match options.retriever {
        Some(retriever) => retriever,
        None => {
            loaded = load_retriever();
            &loaded
        }
    };
    let (
        mut sparse_index,
        previous_files,
        mut previous_chunks,
        mut previous_vectors,
        mut previous_graph,
    ) = open_previous(previous, retriever);
    let rechunk = files_to_rechunk(&previous_files, grammar_available);

    let mut chunks: Vec<Chunk> = Vec::new();
    let mut chunk_ids: Vec<String> = Vec::new();
    // Reused rows land here directly; freshly chunked files leave a `None` hole
    // that the single batched embed pass below fills, so the tokenizer keeps the
    // whole-corpus batching it had before incremental reuse existed.
    let mut vectors: Vec<Option<Vec<f32>>> = Vec::new();
    let mut fresh_rows: Vec<usize> = Vec::new();
    let mut files = FileManifest::new();
    let mut graph = FileGraphs::new();
    let mut skipped_large: Vec<String> = Vec::new();

    let workers = options.index_workers.or_else(get_index_workers);
    let pool = index_pool(workers);
    let display_root = options.display_root.as_deref();
    let previous_layout = PreviousLayout {
        files: &previous_files,
        rows: previous_chunks.len().min(previous_vectors.len()),
        rechunk: &rechunk,
    };
    let prepare = |file_path: &PathBuf| {
        prepare_file(
            file_path,
            display_root,
            max_file_bytes,
            &previous_layout,
            retriever,
        )
    };

    for batch in walk_files(path, &ext_refs, &[]).chunks(INDEX_BATCH_SIZE) {
        // Phase 1 (parallel, order-preserving): read, hash, chunk, encode.
        let prepared: Vec<Prepared> = match &pool {
            Some(pool) => pool.install(|| batch.par_iter().map(prepare).collect()),
            None => batch.iter().map(prepare).collect(),
        };

        // Phase 2 (serial, walk order): everything that mutates the indexes.
        for (file_path, item) in batch.iter().zip(prepared) {
            let file = match item {
                Prepared::Unreadable => continue,
                Prepared::TooLarge(display) => {
                    skipped_large.push(display);
                    continue;
                }
                Prepared::Ready(file) => *file,
            };
            let PreparedFile {
                indexed_path,
                language,
                hash,
                chars,
                payload,
            } = file;
            // `to_string_lossy` is not injective: on Unix, file names that
            // differ only in invalid UTF-8 bytes collapse to the same display
            // path, and the sparse chunk ids derived from it would then collide
            // and abort the whole build. Keep the first such file and skip the
            // rest, as a valid UTF-8 tree can never hit this.
            if files.contains_key(&indexed_path) {
                eprintln!(
                    "csp: skipping {}: its display path collides with an already indexed file \
                     (non-UTF-8 file name)",
                    escape_control(&file_path.display().to_string())
                );
                continue;
            }
            let previous_entry = previous_files.get(&indexed_path);

            let reused = take_previous_rows(
                previous_entry.filter(|_| !rechunk.contains(&indexed_path)),
                &hash,
                &mut previous_chunks,
                &mut previous_vectors,
            );
            let start = chunks.len();
            let (file_chunks, missing_grammar, file_graph) = match reused {
                Some((file_chunks, file_vectors)) => {
                    vectors.extend(file_vectors.into_iter().map(Some));
                    let missing = previous_entry.and_then(|e| e.missing_grammar.clone());
                    (file_chunks, missing, previous_graph.remove(&indexed_path))
                }
                None => {
                    let fresh = match payload {
                        Payload::Fresh(fresh) => fresh,
                        // Reuse was predicted but the rows were gone: chunk
                        // the file here after all, skipping it if it vanished.
                        Payload::Unchanged => match std::fs::read(file_path) {
                            Ok(bytes) => {
                                chunk_and_encode(&bytes, &indexed_path, language, retriever)
                            }
                            Err(_) => continue,
                        },
                    };
                    reindex_file(&mut sparse_index, &indexed_path, fresh.docs, previous_entry)?;
                    fresh_rows.extend(start..start + fresh.chunks.len());
                    vectors.extend(std::iter::repeat_n(None, fresh.chunks.len()));
                    (fresh.chunks, fresh.missing_grammar, fresh.graph)
                }
            };
            if let Some(file_graph) = file_graph {
                graph.insert(indexed_path.clone(), file_graph);
            }

            let count = file_chunks.len();
            chunk_ids.extend((0..count).map(|slot| make_chunk_id(&indexed_path, slot)));
            chunks.extend(file_chunks);
            let entry = FileManifestEntry {
                hash,
                start,
                count,
                missing_grammar,
                chars: Some(chars),
            };
            files.insert(indexed_path, entry);
        }
    }

    // Files that vanished since the previous index: drop their postings.
    for (indexed_path, entry) in &previous_files {
        if !files.contains_key(indexed_path) {
            reindex_file(&mut sparse_index, indexed_path, Vec::new(), Some(entry))?;
        }
    }

    // Warn before the empty check so a tree of only oversized files explains
    // itself rather than just reporting "no supported files".
    if let Some(warning) = skipped_large_warning(
        &skipped_large,
        max_file_bytes,
        options.max_file_bytes.is_none(),
    ) {
        eprintln!("csp: {warning}");
    }

    if chunks.is_empty() {
        return Err(format!(
            "No supported files found under {}.",
            path.display()
        ));
    }

    let vectors = embed_fresh_rows(options.model, &chunks, &fresh_rows, vectors)?;

    sparse_index.set_doc_order(chunk_ids)?;
    let semantic_index = SelectableBasicBackend::from_normalized(vectors)?;

    Ok(CreateIndexResult {
        sparse_index,
        semantic_index,
        chunks,
        files,
        graph,
    })
}

#[cfg(test)]
mod grammar_tests;
#[cfg(test)]
mod tests;
