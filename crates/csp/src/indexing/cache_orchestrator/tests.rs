use super::*;
use crate::indexing::cache::{resolve_cache_dir, CacheLocation};
use crate::indexing::dense::{make_stub_model, SelectableBasicBackend, DEFAULT_MODEL_NAME};
use crate::indexing::index::{CspIndexState, DEFAULT_CONTENT};
use crate::indexing::lexical::BM25;
use crate::indexing::sparse::Bm25Index;
use crate::indexing::sparse_index::tests::identity_model;
use crate::types::{Chunk, ContentType};
use tempfile::tempdir;

/// The dense model a cache built with `name` is checked against.
pub(super) fn query_model(name: &str) -> Model {
    load_model(Some(name)).0
}

fn make_chunk(file_path: &str, content: &str) -> Chunk {
    Chunk {
        content: content.to_string(),
        file_path: file_path.to_string(),
        start_line: 1,
        end_line: 10,
        language: Some("typescript".to_string()),
        definitions: None,
    }
}

fn build_index(chunks: Vec<Chunk>) -> CspIndex {
    let model = make_stub_model(4);
    let vectors = vec![vec![1.0, 0.0, 0.0, 0.0]; chunks.len()];
    CspIndex::new(CspIndexState {
        model,
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&vec![
            vec!["x".to_string()];
            chunks.len()
        ])),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vectors).unwrap(),
        chunks,
        model_path: "test-model".to_string(),
        root: None,
        content: DEFAULT_CONTENT.to_vec(),
        files: Default::default(),
        graph: Default::default(),
    })
}

#[test]
fn hash_path_normalizes_platform_separators() {
    assert_eq!(normalized_hash_path(Path::new(r"src\lib.rs")), "src/lib.rs");
    assert_eq!(normalized_hash_path(Path::new("src/lib.rs")), "src/lib.rs");
}

#[test]
fn try_reuse_rejects_stale_chunk_size() {
    let chunks = vec![make_chunk("a.ts", "A")];
    let idx = build_index(chunks);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), Some("deadbeef")).unwrap();

    // Fresh cache (matching hash + current chunk_size) is reused.
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_some());

    // Rewrite the manifest with a different chunk_size → stale → rebuild.
    let manifest_path = dir.path().join("manifest.json");
    let raw = std::fs::read_to_string(&manifest_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["chunkSize"] = serde_json::json!(9999);
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_none());

    // A manifest predating the field (absent chunkSize) is also stale.
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value.as_object_mut().unwrap().remove("chunkSize");
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_none());
}

#[test]
fn try_reuse_rejects_mismatched_model_kind() {
    let idx = build_index(vec![make_chunk("a.ts", "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), Some("deadbeef")).unwrap();

    let manifest_path = dir.path().join("manifest.json");
    let raw = std::fs::read_to_string(&manifest_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["modelKind"] = serde_json::json!("static");
    std::fs::write(&manifest_path, value.to_string()).unwrap();

    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_none());
}

#[test]
fn try_reuse_rejects_stale_model() {
    let chunks = vec![make_chunk("a.ts", "A")];
    let idx = build_index(chunks);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), Some("deadbeef")).unwrap();

    // Same model → reused; a different model (e.g. after a default bump to
    // `-v2`) → stale even with a matching hash + chunk_size.
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_some());
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "other-model",
        &Retriever::Bm25,
        &query_model("other-model")
    )
    .is_none());
}

/// A cache built with one sparse retriever is never served as the other, nor
/// a Shimmer cache under a different sparse model.
#[test]
fn try_reuse_rejects_another_sparse_retriever() {
    let idx = build_index(vec![make_chunk("a.ts", "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), Some("deadbeef")).unwrap();
    let manifest = read_json(&dir.path().join("manifest.json"));
    assert_eq!(manifest["retriever"], BM25);
    assert!(manifest["sparseModelId"].is_null());

    let shimmer = |model_id: &str| Retriever::Shimmer {
        model: identity_model(),
        model_id: model_id.to_string(),
    };
    let reuse = |retriever: &Retriever| {
        try_reuse(
            dir.path(),
            false,
            Some("deadbeef"),
            "test-model",
            retriever,
            &query_model("test-model"),
        )
    };
    assert!(reuse(&Retriever::Bm25).is_some());
    assert!(reuse(&shimmer("csp-test/shimmer")).is_none());

    // Record the cache as Shimmer-built: BM25 and another model must not reuse it.
    let manifest_path = dir.path().join("manifest.json");
    let mut value = read_json(&manifest_path);
    value["retriever"] = serde_json::json!("shimmer");
    value["sparseModelId"] = serde_json::json!("csp-test/shimmer");
    write_json(&manifest_path, &value);
    assert!(reuse(&Retriever::Bm25).is_none());
    assert!(reuse(&shimmer("csp-test/other")).is_none());
}

/// A schema-2 cache (BM25 era) is rebuilt, never read as schema 3.
#[test]
fn try_reuse_rejects_a_schema_2_cache() {
    let idx = build_index(vec![make_chunk("a.ts", "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), Some("deadbeef")).unwrap();
    let manifest_path = dir.path().join("manifest.json");
    let mut value = read_json(&manifest_path);
    value["schemaVersion"] = serde_json::json!(2);
    value.as_object_mut().unwrap().remove("retriever");
    value.as_object_mut().unwrap().remove("sparseModelId");
    write_json(&manifest_path, &value);
    assert!(try_reuse(
        dir.path(),
        false,
        Some("deadbeef"),
        "test-model",
        &Retriever::Bm25,
        &query_model("test-model")
    )
    .is_none());
    assert!(CspIndex::load_from_disk(dir.path()).is_err());
}

// --- load_or_build_index ---

/// A missing local source fails with the path error before anything is
/// created or loaded.
#[test]
fn load_or_build_rejects_a_missing_local_path() {
    let home = tempdir().unwrap();
    let missing = home.path().join("no-such-dir");
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join("cache")),
        ..Default::default()
    };
    let err = load_or_build_index(&missing.to_string_lossy(), &opts).unwrap_err();
    assert!(err.starts_with("Path does not exist"), "{err}");
    assert!(
        !home.path().join("cache").exists(),
        "a cache dir was created"
    );
}

#[test]
fn load_or_build_miss_then_hit_then_invalidate() {
    let home = tempdir().unwrap();
    let src = tempdir().unwrap();
    let base = home.path().join(".csp");
    std::fs::write(
        src.path().join("a.ts"),
        "export function alpha() { return 1 }\n",
    )
    .unwrap();
    let src_str = src.path().to_string_lossy().into_owned();
    let opts = LoadOrBuildOptions {
        base_dir: Some(base.clone()),
        ..Default::default()
    };

    // Miss: builds and writes a manifest.
    let first = load_or_build_index(&src_str, &opts).unwrap();
    assert!(!first.chunks.is_empty());
    let cache_dir = resolve_cache_dir(
        &src_str,
        DEFAULT_CONTENT,
        &CacheLocation {
            base_dir: Some(base.clone()),
            git_ref: None,
        },
    );
    let manifest_path = cache_dir.join("manifest.json");
    assert!(manifest_path.exists());

    // Add an ignored sentinel to make reuse observable: a rebuild rewrites the
    // manifest from the typed struct and removes this extra field.
    let raw = std::fs::read_to_string(&manifest_path).unwrap();
    let mut manifest: serde_json::Value = serde_json::from_str(&raw).unwrap();
    manifest["reuseSentinel"] = serde_json::json!(true);
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();

    // Hit: a second call reuses the cache without rewriting the manifest.
    let second = load_or_build_index(&src_str, &opts).unwrap();
    assert_eq!(second.chunks.len(), first.chunks.len());
    let after_hit: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(after_hit["reuseSentinel"], serde_json::json!(true));

    // Invalidation: add a file → content hash changes → rebuild reflects it.
    std::fs::write(
        src.path().join("b.ts"),
        "export function beta() { return 2 }\n",
    )
    .unwrap();
    let third = load_or_build_index(&src_str, &opts).unwrap();
    assert!(third.chunks.iter().any(|c| c.file_path == "b.ts"));
    assert!(third.chunks.len() >= first.chunks.len());
}

// --- load_previous_for_incremental (mirrors upstream tests/index/test_create.py) ---

/// Build a real, well-formed cache for a two-file source and return
/// `(source dir, cache dir)`; `home` keeps the cache alive for the caller.
pub(super) fn build_valid_cache(home: &Path) -> (tempfile::TempDir, PathBuf) {
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "function alpha() { return 1 }\n").unwrap();
    std::fs::write(src.path().join("b.ts"), "function beta() { return 2 }\n").unwrap();
    let src_str = src.path().to_string_lossy().into_owned();
    let base = home.join(".csp");
    let opts = LoadOrBuildOptions {
        base_dir: Some(base.clone()),
        ..Default::default()
    };
    load_or_build_index(&src_str, &opts).unwrap();
    let cache_dir = resolve_cache_dir(
        &src_str,
        DEFAULT_CONTENT,
        &CacheLocation {
            base_dir: Some(base),
            git_ref: None,
        },
    );
    (src, cache_dir)
}

pub(super) fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub(super) fn write_json(path: &Path, value: &serde_json::Value) {
    std::fs::write(path, value.to_string()).unwrap();
}

#[test]
fn load_previous_for_incremental_happy_path() {
    let home = tempdir().unwrap();
    let (_src, cache_dir) = build_valid_cache(home.path());

    let previous = load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT,
    )
    .unwrap();
    assert_eq!(previous.chunks.len(), previous.vectors.len());
    assert_eq!(
        previous.chunks.len(),
        previous.sparse_index.doc_order().len()
    );
    assert!(previous.files.contains_key("a.ts"));
    assert!(previous.files.contains_key("b.ts"));
}

#[test]
fn load_previous_for_incremental_fails_closed() {
    for corrupt in [
        "missing_cache",
        "missing_files_key",
        "metadata_mismatch",
        "schema_version_mismatch",
        "component_length_mismatch",
        "length_mismatch",
        "overlapping_entries",
        "sparse_order_mismatch",
        "corrupt_json",
    ] {
        let home = tempdir().unwrap();
        let cache_dir = if corrupt == "missing_cache" {
            home.path().join("no-such-cache")
        } else {
            let (_src, cache_dir) = build_valid_cache(home.path());
            let manifest_path = cache_dir.join("manifest.json");
            let mut manifest = read_json(&manifest_path);
            match corrupt {
                "missing_files_key" => {
                    manifest.as_object_mut().unwrap().remove("files");
                }
                "metadata_mismatch" => manifest["modelId"] = serde_json::json!("other/model"),
                "schema_version_mismatch" => manifest["schemaVersion"] = serde_json::json!(1),
                "component_length_mismatch" => {
                    let chunks_path = cache_dir.join("chunks.json");
                    let mut chunks = read_json(&chunks_path);
                    chunks.as_array_mut().unwrap().pop();
                    write_json(&chunks_path, &chunks);
                }
                "length_mismatch" => {
                    let count = manifest["files"]["a.ts"]["count"].as_u64().unwrap();
                    manifest["files"]["a.ts"]["count"] = serde_json::json!(count + 5);
                }
                "overlapping_entries" => {
                    let start = manifest["files"]["a.ts"]["start"].clone();
                    manifest["files"]["b.ts"]["start"] = start;
                }
                "sparse_order_mismatch" => {
                    let retriever = load_retriever();
                    let mut sparse = LexicalIndex::load(&cache_dir, &retriever).unwrap();
                    let mut order = sparse.doc_order().to_vec();
                    order.reverse();
                    sparse.set_doc_order(order).unwrap();
                    sparse.save(&cache_dir).unwrap();
                }
                "corrupt_json" => {
                    std::fs::write(&manifest_path, "{not json").unwrap();
                }
                _ => unreachable!(),
            }
            if corrupt != "corrupt_json" {
                write_json(&manifest_path, &manifest);
            }
            cache_dir
        };

        assert!(
            load_previous_for_incremental(
                &cache_dir,
                DEFAULT_MODEL_NAME,
                &load_retriever(),
                &query_model(DEFAULT_MODEL_NAME),
                DEFAULT_CONTENT
            )
            .is_none(),
            "case {corrupt} should fail closed"
        );
    }
}

#[test]
fn load_previous_for_incremental_compares_content_as_a_set() {
    let home = tempdir().unwrap();
    let (_src, cache_dir) = build_valid_cache(home.path());
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    let duplicated = [ContentType::Code, ContentType::Code];

    // Same length, and every requested type is present in the manifest — but
    // the manifest also covers docs the request does not ask for.
    manifest["content"] = serde_json::json!(["code", "docs"]);
    write_json(&manifest_path, &manifest);
    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        &duplicated
    )
    .is_none());

    // Repetition on the request side is irrelevant once the sets agree.
    manifest["content"] = serde_json::json!(["code"]);
    write_json(&manifest_path, &manifest);
    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        &duplicated
    )
    .is_some());
}

#[test]
fn load_or_build_reuses_unchanged_files_on_incremental_rebuild() {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let src_str = src.path().to_string_lossy().into_owned();
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };

    // Plant a sentinel in the cached chunk for the file that will not change: it
    // can only reach the rebuilt index by being reused from the previous index.
    let chunks_path = cache_dir.join("chunks.json");
    let mut chunks = read_json(&chunks_path);
    let a_chunk = chunks
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["filePath"] == "a.ts")
        .unwrap();
    let content = format!("{}/*reused*/", a_chunk["content"].as_str().unwrap());
    a_chunk["content"] = serde_json::json!(content);
    write_json(&chunks_path, &chunks);
    let b_hash_before =
        read_json(&cache_dir.join("manifest.json"))["files"]["b.ts"]["hash"].clone();

    // Change b.ts → whole-tree hash mismatch → incremental rebuild.
    std::fs::write(src.path().join("b.ts"), "function beta() { return 22 }\n").unwrap();
    let rebuilt = load_or_build_index(&src_str, &opts).unwrap();

    let a_chunk = rebuilt
        .chunks
        .iter()
        .find(|c| c.file_path == "a.ts")
        .unwrap();
    assert!(a_chunk.content.ends_with("/*reused*/"));
    let b_chunk = rebuilt
        .chunks
        .iter()
        .find(|c| c.file_path == "b.ts")
        .unwrap();
    assert!(b_chunk.content.contains("22"));

    // The persisted manifest now records b.ts's new hash and is a valid seed.
    let manifest = read_json(&cache_dir.join("manifest.json"));
    assert_ne!(manifest["files"]["b.ts"]["hash"], b_hash_before);
    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT
    )
    .is_some());
}

#[test]
fn source_fingerprint_changes_when_git_info_exclude_grows() {
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "export const a = 1\n").unwrap();
    std::fs::write(src.path().join("b.ts"), "export const b = 2\n").unwrap();
    std::fs::create_dir_all(src.path().join(".git/info")).unwrap();
    let src_str = src.path().to_string_lossy().into_owned();

    let before = source_fingerprint(&src_str, &[ContentType::Code]).unwrap();
    std::fs::write(src.path().join(".git/info/exclude"), "b.ts\n").unwrap();
    let after = source_fingerprint(&src_str, &[ContentType::Code]).unwrap();
    assert_ne!(before, after);
}

/// The rebuild embeds with the model the caller resolved, not a fresh lookup,
/// so it can't differ from the model the cache was checked against (#159).
#[test]
fn rebuild_embeds_with_the_resolved_query_model() {
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "export const alpha = 1\n").unwrap();
    let index = CspIndex::from_path_with_models(
        src.path(),
        &LoadOptions::default(),
        None,
        Retriever::Bm25,
        make_stub_model(7),
        "csp-test/resolved-model".to_string(),
    )
    .unwrap();
    assert_eq!(index.model.dim(), 7);
    assert_eq!(index.semantic_index.dim, 7);
    assert_eq!(index.model_path, "csp-test/resolved-model");
}

/// A cached index whose `chunks.json` was reordered (same size, same manifest
/// hash) fails `load_from_disk`, so `try_reuse` misses and the cache is
/// rebuilt instead of serving sparse scores for the wrong chunks (#160).
#[test]
fn load_or_build_rebuilds_a_cache_with_reordered_chunks() {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let chunks_path = cache_dir.join("chunks.json");
    let mut chunks = read_json(&chunks_path);
    let list = chunks.as_array_mut().unwrap();
    assert_eq!(list.len(), 2);
    list.swap(0, 1);
    write_json(&chunks_path, &chunks);
    let err = CspIndex::load_from_disk(&cache_dir).unwrap_err();
    assert!(err.contains("inconsistent layout"), "{err}");

    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    let rebuilt = load_or_build_index(&src.path().to_string_lossy(), &opts).unwrap();
    let paths: Vec<&str> = rebuilt
        .chunks
        .iter()
        .map(|c| c.file_path.as_str())
        .collect();
    assert_eq!(paths, ["a.ts", "b.ts"]);
    // The rewritten cache loads again.
    CspIndex::load_from_disk(&cache_dir).unwrap();
}

/// #209: the cache write records the ref the entry is keyed with, so the
/// orphan sweep can recompute the key and keeps a live `--ref` entry.
#[test]
fn cache_write_records_its_key_ref_and_survives_the_orphan_sweep() {
    use crate::indexing::cache::clear_orphan_indexes;
    let home = tempdir().unwrap();
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "function alpha() { return 1 }\n").unwrap();
    let src_str = src.path().to_string_lossy().into_owned();
    let base = home.path().join(".csp");
    for git_ref in [None, Some("v1")] {
        let location = CacheLocation {
            base_dir: Some(base.clone()),
            git_ref: git_ref.map(str::to_string),
        };
        let opts = LoadOrBuildOptions {
            base_dir: Some(base.clone()),
            git_ref: git_ref.map(str::to_string),
            ..Default::default()
        };
        load_or_build_index(&src_str, &opts).unwrap();
        let cache_dir = resolve_cache_dir(&src_str, DEFAULT_CONTENT, &location);
        let manifest = read_json(&cache_dir.join("manifest.json"));
        let expected = serde_json::json!({
            "source": crate::indexing::source::source_key(&src_str),
            "ref": git_ref,
        });
        assert_eq!(manifest["cacheKey"], expected);
    }

    let location = CacheLocation {
        base_dir: Some(base),
        git_ref: None,
    };
    assert!(clear_orphan_indexes(&location).unwrap().is_empty());
}

#[test]
fn incremental_rebuild_reuses_definitions_of_unchanged_files() {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let src_str = src.path().to_string_lossy().into_owned();
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    // A sentinel definition on the unchanged file's chunk can only reach the
    // rebuilt index by being carried over from the previous index.
    let chunks_path = cache_dir.join("chunks.json");
    let mut chunks = read_json(&chunks_path);
    let a_chunk = chunks
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["filePath"] == "a.ts")
        .unwrap();
    a_chunk["definitions"] =
        serde_json::json!([{ "name": "reusedSentinel", "kind": "function", "line": 1 }]);
    write_json(&chunks_path, &chunks);

    std::fs::write(src.path().join("b.ts"), "function beta() { return 22 }\n").unwrap();
    let rebuilt = load_or_build_index(&src_str, &opts).unwrap();
    let a_chunk = rebuilt
        .chunks
        .iter()
        .find(|c| c.file_path == "a.ts")
        .unwrap();
    let names: Vec<&str> = a_chunk
        .definitions
        .iter()
        .flatten()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["reusedSentinel"]);
    // And it is persisted again for the next reuse.
    let persisted = read_json(&chunks_path);
    let a_entry = persisted
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["filePath"] == "a.ts")
        .unwrap();
    assert_eq!(a_entry["definitions"][0]["name"], "reusedSentinel");
}

#[test]
fn load_or_build_rebuilds_a_schema_6_cache() {
    // AC-007 (#132): a cache written before call-graph facts (schema 6, no
    // `graph.json`) is rebuilt, not searched or reused with its edges missing.
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let src_str = src.path().to_string_lossy().into_owned();
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["schemaVersion"] = serde_json::json!(6);
    write_json(&manifest_path, &manifest);
    std::fs::remove_file(cache_dir.join("graph.json")).unwrap();

    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT
    )
    .is_none());
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    load_or_build_index(&src_str, &opts).unwrap();
    assert_eq!(
        read_json(&manifest_path)["schemaVersion"],
        serde_json::json!(crate::indexing::index::INDEX_SCHEMA_VERSION)
    );
    assert!(cache_dir.join("graph.json").exists());
}

#[test]
fn load_or_build_rebuilds_a_schema_5_cache() {
    // A cache written by csp 0.1.16 (schema 5) records no definitions: it is
    // rebuilt, not searched or reused incrementally with them missing.
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let src_str = src.path().to_string_lossy().into_owned();
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["schemaVersion"] = serde_json::json!(5);
    write_json(&manifest_path, &manifest);
    let chunks_path = cache_dir.join("chunks.json");
    let mut chunks = read_json(&chunks_path);
    for chunk in chunks.as_array_mut().unwrap() {
        chunk.as_object_mut().unwrap().remove("definitions");
        chunk["content"] = serde_json::json!("stale schema-5 chunk");
    }
    write_json(&chunks_path, &chunks);

    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT
    )
    .is_none());
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    let rebuilt = load_or_build_index(&src_str, &opts).unwrap();
    assert!(rebuilt
        .chunks
        .iter()
        .all(|c| c.content != "stale schema-5 chunk"));
    assert_eq!(
        read_json(&manifest_path)["schemaVersion"],
        serde_json::json!(crate::indexing::index::INDEX_SCHEMA_VERSION)
    );
}

#[test]
fn load_or_build_rebuilds_a_schema_7_cache() {
    // A cache written by csp 0.1.17 (schema 7) has call sites without
    // qualifiers, owners and aliases: it is rebuilt, not reused incrementally.
    assert_old_graph_schema_is_rebuilt(7);
}

#[test]
fn load_or_build_rebuilds_a_schema_8_cache() {
    // A schema-8 cache has no receiver bindings: rebuilt, not read as if its
    // call facts were complete (AC-009).
    assert_old_graph_schema_is_rebuilt(8);
}

#[test]
fn load_or_build_rebuilds_a_schema_9_cache() {
    // A schema-9 cache attributes C and C++ body calls to the enclosing
    // class or file: rebuilt, not read as if its callers were complete (AC-011).
    assert_old_graph_schema_is_rebuilt(9);
}

fn assert_old_graph_schema_is_rebuilt(version: u32) {
    let home = tempdir().unwrap();
    let (src, cache_dir) = build_valid_cache(home.path());
    let src_str = src.path().to_string_lossy().into_owned();
    let manifest_path = cache_dir.join("manifest.json");
    let mut manifest = read_json(&manifest_path);
    manifest["schemaVersion"] = serde_json::json!(version);
    write_json(&manifest_path, &manifest);
    let stale = format!("stale schema-{version} chunk");
    let chunks_path = cache_dir.join("chunks.json");
    let mut chunks = read_json(&chunks_path);
    for chunk in chunks.as_array_mut().unwrap() {
        chunk["content"] = serde_json::json!(stale);
    }
    write_json(&chunks_path, &chunks);

    assert!(load_previous_for_incremental(
        &cache_dir,
        DEFAULT_MODEL_NAME,
        &load_retriever(),
        &query_model(DEFAULT_MODEL_NAME),
        DEFAULT_CONTENT
    )
    .is_none());
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    let rebuilt = load_or_build_index(&src_str, &opts).unwrap();
    assert!(rebuilt.chunks.iter().all(|c| c.content != stale));
    assert_eq!(
        read_json(&manifest_path)["schemaVersion"],
        serde_json::json!(crate::indexing::index::INDEX_SCHEMA_VERSION)
    );
}
