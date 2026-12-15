//! Build-or-reuse orchestration for the global on-disk index cache (the
//! `get_validated_cache` / `load_previous_for_incremental` half of semble
//! `cache.py`, adapted to csp's content-hash oracle — ADR-0002 / ADR-0005).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::chunking::source::DESIRED_CHUNK_LENGTH_CHARS;
use crate::indexing::cache::{
    compute_content_hash_from_paths, ensure_cache_dir, resolve_cache_dir, CacheLocation,
};
use crate::indexing::dense::SelectableBasicBackend;
use crate::indexing::dense::{load_model, Model, DEFAULT_MODEL_NAME};
use crate::indexing::file_walker::walk_files;
use crate::indexing::files::get_extensions;
use crate::indexing::files::get_max_file_bytes;
use crate::indexing::grammars::{chunker_fingerprint, files_to_rechunk, grammar_available_offline};
use crate::indexing::index::{
    content_or_default, ensure_dir, parse_manifest, read_chunks, read_graph, CacheKeyInputs,
    CspIndex, IndexManifest, LoadOptions, INDEX_SCHEMA_VERSION,
};
use crate::indexing::lexical::{load_retriever, LexicalIndex, Retriever};
use crate::indexing::source::source_key;
use crate::indexing::types::PreviousIndex;
use crate::types::ContentType;
use crate::utils::is_git_url;

/// Options for [`load_or_build_index`].
#[derive(Debug, Clone, Default)]
pub struct LoadOrBuildOptions {
    pub base_dir: Option<PathBuf>,
    pub git_ref: Option<String>,
    pub content: Option<Vec<ContentType>>,
    pub model_path: Option<String>,
}

fn normalized_hash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Collect the source files `from_path` would index as sorted hash inputs.
/// File contents are read later, one at a time, by the hashing helper.
fn collect_source_paths(root: &Path, content: &[ContentType]) -> Vec<(String, PathBuf)> {
    let resolved = get_extensions(content, None);
    let ext_refs: Vec<&str> = resolved.iter().map(String::as_str).collect();
    let mut files = Vec::new();
    // Same ceiling as `create_index_from_path`, so the fingerprint tracks
    // exactly the files that get indexed.
    let max_file_bytes = get_max_file_bytes();
    for file_path in walk_files(root, &ext_refs, &[]) {
        let Ok(meta) = std::fs::metadata(&file_path) else {
            continue;
        };
        if meta.len() > max_file_bytes {
            continue;
        }
        let rel = file_path.strip_prefix(root).unwrap_or(&file_path);
        files.push((normalized_hash_path(rel), file_path));
    }
    files
}

/// Content-hash fingerprint of a local source tree — the same oracle
/// [`load_or_build_index`] uses to decide cache validity. Returns `None` for git
/// URLs, which are URL+ref keyed and have no cheap live hash.
pub fn source_fingerprint(source: &str, content: &[ContentType]) -> Option<String> {
    if is_git_url(source) {
        return None;
    }
    Some(compute_content_hash_from_paths(collect_source_paths(
        Path::new(source),
        content,
    )))
}

/// Load a cached index for `source` if fresh, else build, persist, and return.
pub fn load_or_build_index(source: &str, options: &LoadOrBuildOptions) -> Result<CspIndex, String> {
    let content = content_or_default(options.content.clone());
    let is_git = is_git_url(source);
    // Fail on a bad local path before anything else: no cache directory is
    // created, no model download starts, and no fallback warning is printed.
    if !is_git {
        ensure_dir(Path::new(source))?;
    }

    let location = CacheLocation {
        base_dir: options.base_dir.clone(),
        git_ref: options.git_ref.clone(),
    };
    let cache_dir = resolve_cache_dir(source, &content, &location);
    let base_only = CacheLocation {
        base_dir: options.base_dir.clone(),
        git_ref: None,
    };
    ensure_cache_dir(&cache_dir, &base_only)?;

    // Local sources: the source-file hash is the cache-validity oracle. Git
    // sources are URL+ref keyed (no cheap live hash).
    let source_hash = source_fingerprint(source, &content);

    // The resolved model name the index would be (re)built with. A cache built
    // with a different model must not be reused — its vectors are incompatible
    // (mirrors semble#219 bumping the default to the `-v2` weights).
    let expected_model = options.model_path.as_deref().unwrap_or(DEFAULT_MODEL_NAME);
    // Likewise the sparse retriever: a Shimmer cache is never served when the
    // environment now falls back to BM25, or the other way round.
    let retriever = load_retriever();
    // Resolve the dense model once too. A failed load is retried after an
    // interval, so two lookups in one call could return the stub and then the
    // real model, and a rebuild seeded from a stub cache would mix both.
    let (query_model, _) = load_model(Some(expected_model));

    if let Some(cached) = try_reuse(
        &cache_dir,
        is_git,
        source_hash.as_deref(),
        expected_model,
        &retriever,
        &query_model,
    ) {
        return Ok(cached);
    }

    let load_options = LoadOptions {
        model_path: options.model_path.clone(),
        content: Some(content.clone()),
    };
    let index = if is_git {
        CspIndex::from_git(source, &load_options, options.git_ref.as_deref())?
    } else {
        // Stale (or absent) cache: seed the rebuild with the previous index so
        // unchanged files keep their chunks, vectors, and sparse postings.
        let previous = load_previous_for_incremental(
            &cache_dir,
            expected_model,
            &retriever,
            &query_model,
            &content,
        );
        CspIndex::from_path_with_models(
            Path::new(source),
            &load_options,
            previous,
            retriever,
            query_model,
            expected_model.to_string(),
        )?
    };
    // Record the ref the entry is keyed with, so `clear_orphan_indexes` can
    // recompute the key and tell a current entry from a stale one (#209).
    index.save_with_cache_key(
        &cache_dir,
        source_hash.as_deref(),
        Some(CacheKeyInputs {
            source: source_key(source),
            git_ref: options.git_ref.clone(),
        }),
    )?;
    Ok(index)
}

/// Read and parse `<cache_dir>/manifest.json`, or `None` when absent/malformed.
fn read_manifest(cache_dir: &Path) -> Option<IndexManifest> {
    let raw = std::fs::read_to_string(cache_dir.join("manifest.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    parse_manifest(&value).ok()
}

/// Whether a persisted manifest describes an index the current build
/// parameters could reuse (mirrors upstream `_metadata_matches`).
fn manifest_compatible(
    manifest: &IndexManifest,
    expected_model: &str,
    retriever: &Retriever,
    query_model: &Model,
) -> bool {
    // A schema change means the on-disk artifacts may be laid out differently.
    if manifest.schema_version != INDEX_SCHEMA_VERSION {
        return false;
    }
    // A chunk_size change re-chunks every file, so a cache built with a different
    // target length is stale even if the source files are byte-identical.
    if manifest.chunk_size != Some(DESIRED_CHUNK_LENGTH_CHARS as u32) {
        return false;
    }
    // Likewise a chunker change or another grammar set (a language-pack
    // upgrade, or a build that compiles grammars in) re-chunks unchanged files.
    if manifest.chunker_fingerprint.as_deref() != Some(chunker_fingerprint()) {
        return false;
    }
    // A model change makes the persisted vectors incompatible with queries
    // embedded by the new model, so a cache built with a different model is stale.
    if manifest.model_id != expected_model {
        return false;
    }
    // Sparse postings are only meaningful to the retriever (and, for Shimmer,
    // the model) that produced them.
    if manifest.retriever.as_deref() != Some(retriever.kind())
        || manifest.sparse_model_id.as_deref() != retriever.model_id()
    {
        return false;
    }
    // The persisted vectors and live query model must use the same runtime
    // implementation. This distinguishes a real Model2Vec cache from an offline
    // deterministic-stub cache even when both share the same requested model id.
    manifest.model_kind.as_deref() == Some(query_model.kind())
}

/// Load a compatible cached index as a seed for incremental reindexing, or
/// `None` when the cache is absent, incompatible, or structurally inconsistent
/// (fails closed — a full rebuild is always correct). Port of upstream
/// `load_previous_for_incremental`.
pub(crate) fn load_previous_for_incremental(
    cache_dir: &Path,
    expected_model: &str,
    retriever: &Retriever,
    query_model: &Model,
    content: &[ContentType],
) -> Option<PreviousIndex> {
    let manifest = read_manifest(cache_dir)?;
    if !manifest_compatible(&manifest, expected_model, retriever, query_model) {
        return None;
    }
    // Compare as sets: a length check plus `contains` would accept
    // `[Code, Code]` against `[Code, Docs]`.
    let manifest_content: BTreeSet<&str> = manifest.content.iter().map(|c| c.as_str()).collect();
    let expected_content: BTreeSet<&str> = content.iter().map(|c| c.as_str()).collect();
    if manifest_content != expected_content || manifest.files.is_empty() {
        return None;
    }

    let chunks = read_chunks(cache_dir).ok()?;
    let backend = SelectableBasicBackend::load(cache_dir).ok()?;
    // The persisted rows are concatenated with freshly embedded ones, so a model
    // whose dimension changed under an unchanged id would make the merged matrix
    // ragged — and `from_normalized` would then hard-error out of the rebuild
    // instead of falling back to it. Fail closed here instead. `load` builds
    // every row with exactly `dim` elements, so the backend's dim covers them all.
    if !backend.vectors.is_empty() && backend.dim != query_model.dim() {
        return None;
    }
    let vectors = backend.vectors;
    let sparse_index = LexicalIndex::load(cache_dir, retriever).ok()?;
    let graph = read_graph(cache_dir).ok()?;
    PreviousIndex::try_new(chunks, vectors, manifest.files, sparse_index, graph).ok()
}

/// Reuse a cached index when present and valid, else `None`.
fn try_reuse(
    cache_dir: &Path,
    is_git: bool,
    source_hash: Option<&str>,
    expected_model: &str,
    retriever: &Retriever,
    query_model: &Model,
) -> Option<CspIndex> {
    try_reuse_with(
        cache_dir,
        is_git,
        source_hash,
        expected_model,
        retriever,
        query_model,
        &grammar_available_offline,
    )
}

/// [`try_reuse`] with an injectable offline grammar check.
fn try_reuse_with(
    cache_dir: &Path,
    is_git: bool,
    source_hash: Option<&str>,
    expected_model: &str,
    retriever: &Retriever,
    query_model: &Model,
    grammar_available: &dyn Fn(&str) -> bool,
) -> Option<CspIndex> {
    let manifest = read_manifest(cache_dir)?;
    if !manifest_compatible(&manifest, expected_model, retriever, query_model) {
        return None;
    }
    // Local sources additionally validate the live source-file hash; git sources
    // are URL+ref keyed (no cheap live hash).
    if !is_git && Some(manifest.content_hash.as_str()) != source_hash {
        return None;
    }
    // A file line-chunked for a grammar that now loads offline makes the cache
    // stale. Local sources re-chunk just those files incrementally; git sources
    // rebuild in full (`from_git` takes no incremental seed).
    if !files_to_rechunk(&manifest.files, grammar_available).is_empty() {
        return None;
    }
    // `load_from_disk` loads the dense model again, and a retried load may have
    // succeeded since `query_model` was resolved. Query with the model the
    // manifest was checked against, so stub vectors never meet the real model;
    // the next call sees the recovered model and rebuilds.
    // (A dimension mismatch keeps a stub aligned to stub or unrecorded-kind
    // vectors; real vectors whose model changed dimension fail to load and are
    // rebuilt.)
    let mut index = CspIndex::load_from_disk(cache_dir).ok()?;
    if index.semantic_index.dim == query_model.dim() {
        index.model = query_model.clone();
    }
    Some(index)
}

#[cfg(test)]
mod chunker_tests;
#[cfg(test)]
mod tests;
