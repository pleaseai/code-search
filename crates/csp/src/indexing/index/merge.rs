//! `CspIndex::merge` — one index over several repos. Port of upstream
//! `SembleIndex.merge` (semble #263; Shimmer sparse merge since #341).

use std::path::{Component, Path, PathBuf};

use indexmap::IndexMap;

use super::{CspIndex, CspIndexState};
use crate::indexing::cache::{home_dir, is_url_scheme};
use crate::indexing::dense::SelectableBasicBackend;
use crate::indexing::file_sizes::FileSizes;
use crate::indexing::lexical::LexicalIndex;
use crate::indexing::types::FileManifest;
use crate::utils::is_git_url;

impl CspIndex {
    /// Merge indexes built from several repos into one that searches them
    /// together, mirroring upstream `SembleIndex.merge`.
    ///
    /// `parts` are `(source, index)` pairs, where `source` is the local path or
    /// git URL the index was built from. Local sources are normalized (`~`
    /// expanded, made absolute, resolved) and the pairs sorted by source, so the
    /// same set of repos always gets the same labels whatever the argument
    /// order. Each label is the source's basename without `.git`; a repeated
    /// name gets `-2`, `-3`, …. Chunk paths become `"{label}/{path}"` and the
    /// result's [`sources`](Self::sources) maps each label to its source.
    ///
    /// Dense vectors are stacked and the sparse indexes merged into one corpus
    /// (BM25 IDF and average length span every repo). Per-file metadata
    /// follows the chunks: the `files` manifest (re-keyed and re-offset, so
    /// `missingGrammar` survives) and the savings `file_sizes`. The merged
    /// index lives in memory only — [`save`](Self::save) refuses it.
    ///
    /// Errors when `parts` is empty, the indexes were built with different
    /// dense models (id, kind, or dimension) or sparse retrievers, a part's
    /// components disagree on their row count, or the same repo is passed twice.
    pub fn merge(parts: Vec<(String, CspIndex)>) -> Result<CspIndex, String> {
        let Some((_, first)) = parts.first() else {
            return Err("No indexes to merge".to_string());
        };
        let (model_path, model_kind, dim) =
            (&first.model_path, first.model.kind(), first.model.dim());
        if parts.iter().any(|(_, index)| {
            index.model_path != *model_path
                || index.model.kind() != model_kind
                || index.model.dim() != dim
        }) {
            return Err("Indexes to merge must be built with the same model.".to_string());
        }
        let retriever = (first.sparse_index.kind(), first.sparse_model_id.as_deref());
        if parts.iter().any(|(_, index)| {
            (index.sparse_index.kind(), index.sparse_model_id.as_deref()) != retriever
        }) {
            return Err(
                "Indexes to merge must be built with the same sparse retriever.".to_string(),
            );
        }
        for (source, index) in &parts {
            if index.chunks.len() != index.semantic_index.vectors.len()
                || index.chunks.len() != index.sparse_index.num_docs()
            {
                return Err(format!(
                    "Index for {source} has inconsistent document counts"
                ));
            }
        }

        let mut resolved: Vec<(String, CspIndex)> = parts
            .into_iter()
            .map(|(source, index)| (normalize_source(&source), index))
            .collect();
        // Sort by resolved source so labels don't depend on argument order.
        resolved.sort_by(|a, b| a.0.cmp(&b.0));
        let mut duplicates: Vec<&str> = resolved
            .windows(2)
            .filter(|pair| pair[0].0 == pair[1].0)
            .map(|pair| pair[0].0.as_str())
            .collect();
        duplicates.dedup();
        if !duplicates.is_empty() {
            return Err(format!(
                "The same repo was passed more than once: {duplicates:?}"
            ));
        }
        let labels = make_labels(resolved.iter().map(|(source, _)| source.as_str()));

        let sparse_parts: Vec<(&str, &LexicalIndex)> = labels
            .iter()
            .zip(&resolved)
            .map(|(label, (_, index))| (label.as_str(), &index.sparse_index))
            .collect();
        let sparse_index = LexicalIndex::merge(&sparse_parts)?;
        let files = merge_files(&labels, &resolved);

        let (model, model_path, sparse_model_id, content) = {
            let first = &resolved[0].1;
            (
                first.model.clone(),
                first.model_path.clone(),
                first.sparse_model_id.clone(),
                first.content.clone(),
            )
        };
        let total: usize = resolved.iter().map(|(_, index)| index.chunks.len()).sum();
        let mut chunks = Vec::with_capacity(total);
        let mut vectors = Vec::with_capacity(total);
        let mut sources = IndexMap::new();
        let mut file_sizes = Vec::new();
        for (label, (source, index)) in labels.into_iter().zip(resolved) {
            chunks.extend(index.chunks.into_iter().map(|mut chunk| {
                chunk.file_path = format!("{label}/{}", chunk.file_path);
                chunk
            }));
            vectors.extend(index.semantic_index.vectors);
            sources.insert(label.clone(), source);
            file_sizes.push((label, index.file_sizes));
        }

        let mut merged = CspIndex::new(CspIndexState {
            model,
            sparse_index,
            sparse_model_id,
            // Rows are already L2-normalised; keep them bit-identical.
            semantic_index: SelectableBasicBackend::from_normalized(vectors)?,
            chunks,
            model_path,
            root: None,
            content,
            files,
        });
        merged.sources = sources;
        merged.file_sizes = FileSizes::merged(file_sizes);
        Ok(merged)
    }
}

/// Upstream's source normalization: a git URL as-is, a local path with `~`
/// expanded and resolved to an absolute path (`Path(s).expanduser().resolve()`).
/// Any `scheme://` source also stays as-is, as in the index cache key. A path
/// that can't be canonicalized (it doesn't exist) is normalized lexically, as
/// Python's non-strict `resolve` does.
pub(super) fn normalize_source(source: &str) -> String {
    if is_url_scheme(source) || is_git_url(source) {
        return source.to_string();
    }
    let expanded = match source.strip_prefix('~') {
        Some("") => home_dir(),
        Some(rest) if rest.starts_with(['/', std::path::MAIN_SEPARATOR]) => {
            home_dir().join(&rest[1..])
        }
        _ => PathBuf::from(source),
    };
    let absolute = std::path::absolute(&expanded).unwrap_or(expanded);
    match absolute.canonicalize() {
        // Resolves symlinks (and Windows junctions), so two spellings of one
        // repo are caught as the same source.
        Ok(resolved) => strip_verbatim(&resolved.to_string_lossy()),
        Err(_) => normalize_lexically(&absolute)
            .to_string_lossy()
            .into_owned(),
    }
}

/// Drop the `\\?\` verbatim prefix Windows `canonicalize` adds, giving the
/// spelling Python's `resolve` returns (`C:\x`, `\\server\share\x`).
fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
    }
}

/// Drop `.` components and fold `..` into its parent, without touching disk.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Upstream's labels: each source's basename without `.git`, with `-2`, `-3`,
/// … appended while the name is taken by an earlier source.
fn make_labels<'a>(sources: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for source in sources {
        let base = Path::new(source)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = base.strip_suffix(".git").unwrap_or(&base).to_string();
        let mut label = name.clone();
        let mut suffix = 2;
        while labels.contains(&label) {
            label = format!("{name}-{suffix}");
            suffix += 1;
        }
        labels.push(label);
    }
    labels
}

/// The parts' file manifests, re-keyed under each label and re-offset into the
/// merged chunk list, so the result tiles it as a built index's does. Empty
/// when a part with chunks has no manifest (a hand-assembled index): a partial
/// manifest would not tile the chunk list.
fn merge_files(labels: &[String], parts: &[(String, CspIndex)]) -> FileManifest {
    let mut files = FileManifest::new();
    let mut offset = 0;
    for (label, (_, index)) in labels.iter().zip(parts) {
        if index.files.is_empty() && !index.chunks.is_empty() {
            return FileManifest::new();
        }
        for (path, entry) in &index.files {
            let mut entry = entry.clone();
            entry.start += offset;
            files.insert(format!("{label}/{path}"), entry);
        }
        offset += index.chunks.len();
    }
    files
}
