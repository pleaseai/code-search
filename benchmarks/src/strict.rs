//! Strict environment: refuse to score a degraded index. csp silently falls
//! back to a stub embedder, to BM25, or to line chunking when a model or
//! grammar can't load; any of those would score something other than the
//! pipeline being measured.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, Result};
use csp::chunking::core::{is_supported_language, language_for};
use csp::indexing::dense::{load_model, Model};
use csp::indexing::file_walker::walk_files;
use csp::indexing::files::{detect_language, get_extensions};
use csp::indexing::index::{LoadOptions, DEFAULT_CONTENT};
use csp::indexing::lexical::{load_retriever, BM25};
use csp::indexing::shimmer::SPARSE_MODEL_ENV;

/// Load the pinned model and refuse to continue on csp's silent stub fallback,
/// which would produce meaningless (but deterministic-looking) scores.
pub fn load_pinned_model(model_dir: &Path) -> Result<LoadOptions> {
    let path = model_dir.to_string_lossy().into_owned();
    let (model, _) = load_model(Some(&path));
    if !matches!(model, Model::Static { .. }) {
        bail!(
            "could not load the pinned model from {path}; refusing to score with the stub embedder"
        );
    }
    Ok(LoadOptions {
        model_path: Some(path),
        content: None,
    })
}

/// Point csp's sparse retriever at the pinned Shimmer directory and refuse to
/// continue on csp's silent BM25 fallback, which would score a different
/// retriever than the one being measured. Call before any thread starts.
pub fn load_pinned_sparse_model(model_dir: &Path) -> Result<()> {
    std::env::set_var(SPARSE_MODEL_ENV, model_dir);
    if load_retriever().kind() == BM25 {
        bail!(
            "could not load the pinned sparse model from {}; refusing to score with the BM25 fallback",
            model_dir.display()
        );
    }
    Ok(())
}

/// Resolve every tree-sitter grammar the repo needs before indexing. A grammar
/// that fails to download makes csp fall back to line chunking, which would
/// change scores between runs; fail loudly instead.
pub fn ensure_grammars(dir: &Path) -> Result<()> {
    let extensions = get_extensions(DEFAULT_CONTENT, None);
    let ext_refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
    let languages: BTreeSet<&str> = walk_files(dir, &ext_refs, &[])
        .iter()
        .filter_map(|p| detect_language(&p.to_string_lossy()))
        .filter(|lang| is_supported_language(lang))
        .collect();
    let missing: Vec<&str> = languages
        .into_iter()
        .filter(|lang| language_for(lang).is_none())
        .collect();
    if !missing.is_empty() {
        bail!(
            "tree-sitter grammar(s) unavailable for {}: {}",
            dir.display(),
            missing.join(", ")
        );
    }
    Ok(())
}
