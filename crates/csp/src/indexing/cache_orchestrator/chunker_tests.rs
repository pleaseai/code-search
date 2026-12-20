//! Cache invalidation on chunker / grammar changes (#94).

use super::tests::{build_valid_cache, query_model, read_json, write_json};
use super::*;
use crate::indexing::index::DEFAULT_CONTENT;
use tempfile::tempdir;

fn incremental_seed(cache_dir: &Path) -> Option<PreviousIndex> {
    load_previous_for_incremental(
        cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT,
    )
}

#[test]
fn another_chunker_fingerprint_invalidates_the_incremental_seed() {
    let home = tempdir().unwrap();
    let (_src, cache_dir) = build_valid_cache(home.path());
    let manifest_path = cache_dir.join("manifest.json");
    assert!(incremental_seed(&cache_dir).is_some());

    let mut manifest = read_json(&manifest_path);
    manifest["chunkerFingerprint"] = serde_json::json!("built-by-another-chunker");
    write_json(&manifest_path, &manifest);
    assert!(incremental_seed(&cache_dir).is_none());

    manifest
        .as_object_mut()
        .unwrap()
        .remove("chunkerFingerprint");
    write_json(&manifest_path, &manifest);
    assert!(incremental_seed(&cache_dir).is_none());
}

/// A schema-3 cache (no `chunkerFingerprint`) is rebuilt in place: no error,
/// and the rewritten manifest is the current schema.
#[test]
fn a_schema_3_cache_is_rebuilt() {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["schemaVersion"] = serde_json::json!(3);
    manifest
        .as_object_mut()
        .unwrap()
        .remove("chunkerFingerprint");
    write_json(&manifest_path, &manifest);
    assert!(incremental_seed(&cache_dir).is_none());

    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    load_or_build_index(&src.path().to_string_lossy(), &opts).unwrap();

    let rebuilt = read_json(&manifest_path);
    assert_eq!(rebuilt["schemaVersion"], INDEX_SCHEMA_VERSION);
    assert_eq!(rebuilt["chunkerFingerprint"], chunker_fingerprint());
}

/// A cache one schema behind the current one (v11 before #301 added C++
/// parameter signatures) is rebuilt, not reused with the new facts missing.
#[test]
fn a_cache_one_schema_behind_is_rebuilt() {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["schemaVersion"] = serde_json::json!(INDEX_SCHEMA_VERSION - 1);
    write_json(&manifest_path, &manifest);
    assert!(incremental_seed(&cache_dir).is_none());

    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    load_or_build_index(&src.path().to_string_lossy(), &opts).unwrap();
    assert_eq!(
        read_json(&manifest_path)["schemaVersion"],
        INDEX_SCHEMA_VERSION
    );
}

/// An unchanged tree is still rebuilt when a file it line-chunked for a
/// missing grammar can now be AST-chunked.
#[test]
fn try_reuse_rejects_a_cache_whose_missing_grammar_now_loads() {
    let home = tempdir().unwrap();
    let (_src, cache_dir) = build_valid_cache(home.path());
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["files"]["a.ts"]["missingGrammar"] = serde_json::json!("fakelang");
    write_json(&manifest_path, &manifest);
    let source_hash = manifest["contentHash"].as_str().unwrap().to_string();
    let model = query_model(DEFAULT_MODEL_NAME);
    let reuse = |available: &dyn Fn(&str) -> bool| {
        try_reuse_with(
            &cache_dir,
            false,
            Some(&source_hash),
            DEFAULT_MODEL_NAME,
            &load_retriever(),
            &model,
            available,
        )
    };

    assert!(reuse(&|_| false).is_some());
    assert!(reuse(&|language| language == "fakelang").is_none());
}
