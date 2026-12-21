use super::*;
use crate::indexing::dense::make_stub_model;
use crate::indexing::sparse::Bm25Index;
use tempfile::tempdir;

fn make_chunk(
    file_path: &str,
    start: u32,
    end: u32,
    language: Option<&str>,
    content: &str,
) -> Chunk {
    Chunk {
        content: content.to_string(),
        file_path: file_path.to_string(),
        start_line: start,
        end_line: end,
        language: language.map(str::to_string),
        definitions: None,
    }
}

fn build_index(chunks: Vec<Chunk>) -> CspIndex {
    build_index_with_graph(chunks, FileGraphs::new())
}

fn build_index_with_graph(chunks: Vec<Chunk>, graph: FileGraphs) -> CspIndex {
    let model = make_stub_model(4);
    let vectors: Vec<Vec<f32>> = (0..chunks.len())
        .map(|i| {
            let mut v = vec![0f32; 4];
            v[0] = (i + 1) as f32;
            v
        })
        .collect();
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
        graph,
    })
}

#[test]
fn stats_zero_for_empty() {
    let idx = build_index(vec![]);
    let stats = idx.stats();
    assert_eq!(stats.indexed_files, 0);
    assert_eq!(stats.total_chunks, 0);
    assert!(stats.languages.is_empty());
}

#[test]
fn stats_reflect_distribution() {
    let chunks = vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "x"),
        make_chunk("a.ts", 11, 20, Some("typescript"), "y"),
        make_chunk("b.py", 1, 5, Some("python"), "z"),
        make_chunk("c.bin", 1, 1, None, "w"),
    ];
    let stats = build_index(chunks).stats();
    assert_eq!(stats.indexed_files, 3);
    assert_eq!(stats.total_chunks, 4);
    assert_eq!(stats.languages.get("typescript"), Some(&2));
    assert_eq!(stats.languages.get("python"), Some(&1));
    assert_eq!(stats.languages.len(), 2);
}

#[test]
fn search_empty_query_and_index() {
    let idx = build_index(vec![make_chunk("a.ts", 1, 1, Some("typescript"), "x")]);
    assert!(idx.search("", &QueryOptions::default()).is_empty());
    assert!(idx.search("   ", &QueryOptions::default()).is_empty());
    let empty = build_index(vec![]);
    assert!(empty
        .search("anything", &QueryOptions::default())
        .is_empty());
}

#[test]
fn search_top_k_zero() {
    let idx = build_index(vec![make_chunk("a.ts", 1, 1, Some("typescript"), "x")]);
    let opts = QueryOptions {
        top_k: Some(0),
        ..Default::default()
    };
    assert!(idx.search("anything", &opts).is_empty());
}

#[test]
fn search_filters_matching_nothing() {
    let chunks = vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "alpha"),
        make_chunk("b.py", 1, 10, Some("python"), "beta"),
    ];
    let idx = build_index(chunks);
    let lang_opts = QueryOptions {
        filter_languages: Some(vec!["nonexistent".to_string()]),
        ..Default::default()
    };
    assert!(idx.search("anything", &lang_opts).is_empty());
    let path_opts = QueryOptions {
        filter_paths: Some(vec!["nope.ts".to_string()]),
        ..Default::default()
    };
    assert!(idx.search("anything", &path_opts).is_empty());
}

#[test]
fn find_related_excludes_seed() {
    let chunks = vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "seed chunk"),
        make_chunk("a.ts", 11, 20, Some("typescript"), "companion 1"),
        make_chunk("b.ts", 1, 5, Some("typescript"), "companion 2"),
    ];
    let idx = build_index(chunks.clone());
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let results = idx.find_related(&chunks[0], &opts);
    assert!(!results.iter().any(|r| r.chunk == chunks[0]));
    assert!(results.len() <= 5);
}

#[test]
fn find_related_restricts_to_seed_language() {
    let chunks = vec![
        make_chunk(
            "a.rs",
            1,
            3,
            Some("rust"),
            "fn add_numbers(a: i32, b: i32) -> i32 { a + b }",
        ),
        make_chunk(
            "b.rs",
            1,
            3,
            Some("rust"),
            "fn add_values(a: i32, b: i32) -> i32 { a + b }",
        ),
        make_chunk(
            "c.py",
            1,
            3,
            Some("python"),
            "def add_numbers(a, b): return a + b",
        ),
        make_chunk(
            "d.py",
            1,
            3,
            Some("python"),
            "def add_values(a, b): return a + b",
        ),
    ];
    let idx = build_index(chunks.clone());
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let results = idx.find_related(&chunks[0], &opts);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].chunk.file_path, "b.rs");
}

#[test]
fn find_related_without_seed_language_searches_whole_index() {
    let chunks = vec![
        make_chunk("a.txt", 1, 3, None, "seed"),
        make_chunk("b.rs", 1, 3, Some("rust"), "fn b() {}"),
        make_chunk("c.py", 1, 3, Some("python"), "def c(): pass"),
    ];
    let idx = build_index(chunks.clone());
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let results = idx.find_related(&chunks[0], &opts);
    let mut paths: Vec<_> = results.iter().map(|r| r.chunk.file_path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, vec!["b.rs", "c.py"]);
}

#[test]
fn find_related_with_empty_seed_language_searches_whole_index() {
    let chunks = vec![
        make_chunk("a.txt", 1, 3, Some(""), "seed"),
        make_chunk("b.rs", 1, 3, Some("rust"), "fn b() {}"),
        make_chunk("c.py", 1, 3, Some("python"), "def c(): pass"),
    ];
    let idx = build_index(chunks.clone());
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let results = idx.find_related(&chunks[0], &opts);
    let mut paths: Vec<_> = results.iter().map(|r| r.chunk.file_path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, vec!["b.rs", "c.py"]);
}

#[test]
fn find_related_returns_empty_when_seed_language_is_absent_from_index() {
    let chunks = vec![make_chunk("a.rs", 1, 3, Some("rust"), "fn a() {}")];
    let idx = build_index(chunks);
    let seed = make_chunk("b.py", 1, 3, Some("python"), "def b(): pass");
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    assert!(idx.find_related(&seed, &opts).is_empty());
}

#[test]
fn save_load_roundtrip() {
    let chunks = vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "A"),
        make_chunk("b.ts", 1, 5, Some("python"), "B"),
    ];
    let idx = build_index(chunks);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(loaded.chunks.len(), 2);
    let paths: Vec<&str> = loaded.chunks.iter().map(|c| c.file_path.as_str()).collect();
    assert_eq!(paths, ["a.ts", "b.ts"]);
    let stats = loaded.stats();
    assert_eq!(stats.total_chunks, 2);
    assert_eq!(stats.languages.get("typescript"), Some(&1));
    assert_eq!(stats.languages.get("python"), Some(&1));
}

#[test]
fn load_missing_directory() {
    let dir = tempdir().unwrap();
    let err = CspIndex::load_from_disk(&dir.path().join("nope")).unwrap_err();
    assert!(err.contains("Index not found"));
}

#[test]
fn load_missing_artifact() {
    let dir = tempdir().unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("Missing:"));
}

#[test]
fn load_schema_version_mismatch() {
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let manifest_path = dir.path().join("manifest.json");
    let raw = std::fs::read_to_string(&manifest_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["schemaVersion"] = serde_json::json!(999);
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.to_lowercase().contains("schema version"));
}

#[test]
fn load_rejects_invalid_content() {
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let manifest_path = dir.path().join("manifest.json");
    let raw = std::fs::read_to_string(&manifest_path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    value["content"] = serde_json::json!(["bogus"]);
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    assert!(CspIndex::load_from_disk(dir.path()).is_err());
}

#[test]
fn save_writes_manifest_fields() {
    let chunks = vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")];
    let idx = build_index(chunks);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let raw = std::fs::read_to_string(dir.path().join("manifest.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["schemaVersion"], INDEX_SCHEMA_VERSION);
    assert_eq!(value["modelId"], "test-model");
    assert_eq!(value["retriever"], "bm25");
    assert!(value["sparseModelId"].is_null());
    assert_eq!(value["content"], serde_json::json!(["code"]));
    assert!(value["contentHash"].as_str().unwrap().len() == 64);
    assert_eq!(
        value["chunkSize"].as_u64(),
        Some(u64::from(DESIRED_CHUNK_LENGTH_CHARS as u32))
    );
    assert!(value["files"].is_object());
}

#[test]
fn save_load_roundtrip_preserves_file_manifest() {
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "export const alpha = 1\n").unwrap();
    let idx = CspIndex::from_path(src.path(), &LoadOptions::default()).unwrap();
    assert!(idx.files.contains_key("a.ts"));

    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(loaded.files, idx.files);
    assert_eq!(
        loaded.sparse_index.doc_order(),
        idx.sparse_index.doc_order()
    );
    assert_eq!(loaded.sparse_index.kind(), idx.sparse_index.kind());
}

#[test]
fn load_rejects_inconsistent_component_counts() {
    let idx = build_index(vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "A"),
        make_chunk("b.ts", 1, 5, Some("python"), "B"),
    ]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let chunks_path = dir.path().join("chunks.json");
    let mut chunks: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&chunks_path).unwrap()).unwrap();
    chunks.pop();
    std::fs::write(&chunks_path, serde_json::to_string(&chunks).unwrap()).unwrap();

    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("inconsistent document counts"));
}

#[test]
fn save_deterministic_content_hash() {
    let chunks = vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")];
    let dir_a = tempdir().unwrap();
    let dir_b = tempdir().unwrap();
    build_index(chunks.clone())
        .save(dir_a.path(), None)
        .unwrap();
    build_index(chunks).save(dir_b.path(), None).unwrap();
    let ha: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir_a.path().join("manifest.json")).unwrap())
            .unwrap();
    let hb: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir_b.path().join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(ha["contentHash"], hb["contentHash"]);
}

#[test]
fn from_path_errors_on_missing() {
    let dir = tempdir().unwrap();
    let err = CspIndex::from_path(&dir.path().join("nope"), &LoadOptions::default()).unwrap_err();
    assert!(err.contains("Path does not exist"));
}

#[test]
fn from_path_errors_on_file() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("f.ts");
    std::fs::write(&file, "x").unwrap();
    let err = CspIndex::from_path(&file, &LoadOptions::default()).unwrap_err();
    assert!(err.contains("Path is not a directory"));
}

#[test]
fn from_path_builds_index() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("sample.ts"), "export const x = 1\n").unwrap();
    let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
    assert!(!idx.chunks.is_empty());
    assert_eq!(idx.content, DEFAULT_CONTENT.to_vec());
}

#[test]
fn from_path_stores_absolute_root_for_relative_path() {
    // Built from a cwd-relative path; `root` must still come out absolute so a
    // reload from another cwd can find the source tree (upstream `path.resolve()`).
    let dir = tempfile::Builder::new().tempdir_in(".").unwrap();
    std::fs::write(dir.path().join("sample.ts"), "export const x = 1\n").unwrap();
    let relative = Path::new(dir.path().file_name().unwrap());
    assert!(relative.is_relative());
    let idx = CspIndex::from_path(relative, &LoadOptions::default()).unwrap();
    let root = idx.root.as_deref().unwrap();
    assert!(Path::new(root).is_absolute(), "root was {root}");
    assert!(root.ends_with(relative.to_str().unwrap()));
}

// --- from_git ---

#[test]
fn from_git_rejects_dash_ref() {
    // No clone runs — the ref guard rejects a flag-injection ref first.
    let err = CspIndex::from_git(
        "file:///nonexistent",
        &LoadOptions::default(),
        Some("--upload-pack=evil"),
    )
    .unwrap_err();
    assert!(err.contains("Invalid git ref"));
}

#[test]
fn from_git_errors_on_bad_url() {
    let dir = tempdir().unwrap();
    let bogus = dir.path().join("not-a-repo");
    let err = CspIndex::from_git(
        &format!("file://{}", bogus.display()),
        &LoadOptions::default(),
        None,
    )
    .unwrap_err();
    assert!(err.contains("git clone failed"));
}

#[test]
fn from_git_clones_and_builds() {
    let repo = tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(repo.path())
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .ok()
    };
    let Some(output) = run(&["init", "-q"]) else {
        return; // git unavailable — skip rather than fail.
    };
    if !output.status.success() {
        return;
    }
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("a.ts"), "export const x = 1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "initial"]);

    let url = format!("file://{}", repo.path().display());
    let idx = CspIndex::from_git(&url, &LoadOptions::default(), None).unwrap();
    assert!(!idx.chunks.is_empty());
    assert_eq!(idx.root.as_deref(), Some(url.as_str()));
}

#[test]
fn from_path_records_file_sizes() {
    let dir = tempdir().unwrap();
    std::fs::write(dir.path().join("sample.ts"), "export const x = 1\n").unwrap();

    let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();

    assert!(idx.file_sizes.is_available());
    // Look it up under the path the chunks carry, so a chunk-path/root drift
    // (absolute paths, a stray prefix) fails here instead of silently zeroing
    // `file_chars` at telemetry time.
    assert_eq!(idx.chunks[0].file_path, "sample.ts");
    assert_eq!(idx.file_sizes.get(&idx.chunks[0].file_path), Some(19));
    assert_eq!(idx.files["sample.ts"].chars, Some(19));
}

/// #243: a file's size is its byte length, like upstream `st_size`, not a
/// character count: 1,000 Hangul syllables are 3,000 UTF-8 bytes.
#[test]
fn from_path_records_non_ascii_file_size_in_bytes() {
    let dir = tempdir().unwrap();
    let text = format!("// {}\n", "가".repeat(1000));
    assert_eq!(text.chars().count(), 1004);
    std::fs::write(dir.path().join("hangul.ts"), &text).unwrap();

    let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();

    // "// " + 1,000 × 3 bytes + "\n".
    assert_eq!(idx.files["hangul.ts"].chars, Some(3004));
    assert_eq!(idx.file_sizes.get("hangul.ts"), Some(3004));
}

/// #93: sizes are persisted with the index, so they survive save/load even
/// once the source is gone, and describe the indexed content rather than the
/// file as it is now.
#[test]
fn load_from_disk_keeps_the_indexed_file_sizes() {
    let source = tempdir().unwrap();
    std::fs::write(source.path().join("sample.ts"), "export const x = 1\n").unwrap();
    std::fs::write(source.path().join("other.ts"), "export const y = 22\n").unwrap();
    let idx = CspIndex::from_path(source.path(), &LoadOptions::default()).unwrap();
    let cache = tempdir().unwrap();
    idx.save(cache.path(), None).unwrap();
    // Edited after indexing: the loaded index still reports the indexed size.
    std::fs::write(source.path().join("sample.ts"), "x".repeat(500)).unwrap();

    let loaded = CspIndex::load_from_disk(cache.path()).unwrap();
    assert_eq!(loaded.file_sizes.get("sample.ts"), Some(19));

    std::fs::remove_dir_all(source.path()).unwrap();
    let loaded = CspIndex::load_from_disk(cache.path()).unwrap();
    assert_eq!(loaded.file_sizes.get("sample.ts"), Some(19));
    assert_eq!(loaded.file_sizes.get("other.ts"), Some(20));
}

/// A schema-5 index written before sizes were persisted (a dev build since
/// #208) still loads; its files simply have no size (`file_chars` 0).
#[test]
fn load_from_disk_accepts_a_manifest_without_file_sizes() {
    let source = tempdir().unwrap();
    std::fs::write(source.path().join("sample.ts"), "export const x = 1\n").unwrap();
    let idx = CspIndex::from_path(source.path(), &LoadOptions::default()).unwrap();
    let cache = tempdir().unwrap();
    idx.save(cache.path(), None).unwrap();
    let manifest_path = cache.path().join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    for entry in manifest["files"].as_object_mut().unwrap().values_mut() {
        entry.as_object_mut().unwrap().remove("chars");
    }
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();

    let loaded = CspIndex::load_from_disk(cache.path()).unwrap();
    assert_eq!(loaded.chunks.len(), idx.chunks.len());
    assert!(!loaded.file_sizes.is_available());
    assert_eq!(loaded.file_sizes.get("sample.ts"), None);
}

/// #93: a partial reindex records the changed file's new size, keeps the
/// unchanged file's, and drops the removed file's.
#[test]
fn from_path_incremental_refreshes_file_sizes() {
    let source = tempdir().unwrap();
    std::fs::write(source.path().join("kept.ts"), "export const k = 1\n").unwrap();
    std::fs::write(source.path().join("edited.ts"), "export const e = 1\n").unwrap();
    std::fs::write(source.path().join("removed.ts"), "export const r = 1\n").unwrap();
    let index_dir = tempdir().unwrap();
    CspIndex::from_path(source.path(), &LoadOptions::default())
        .unwrap()
        .save(index_dir.path(), None)
        .unwrap();
    std::fs::write(
        source.path().join("edited.ts"),
        "export const edited = 12345\n",
    )
    .unwrap();
    std::fs::remove_file(source.path().join("removed.ts")).unwrap();

    let idx =
        CspIndex::from_path_incremental(source.path(), &LoadOptions::default(), index_dir.path())
            .unwrap();
    assert_eq!(idx.file_sizes.get("kept.ts"), Some(19));
    assert_eq!(idx.file_sizes.get("edited.ts"), Some(28));
    assert_eq!(idx.file_sizes.get("removed.ts"), None);
    assert!(!idx.files.contains_key("removed.ts"));
}

#[test]
fn from_path_incremental_builds_fully_without_a_seed() {
    let source = tempdir().unwrap();
    std::fs::write(source.path().join("sample.ts"), "export const x = 1\n").unwrap();
    let empty = tempdir().unwrap();

    let idx = CspIndex::from_path_incremental(
        source.path(),
        &LoadOptions::default(),
        &empty.path().join("missing"),
    )
    .unwrap();

    assert_eq!(idx.stats().indexed_files, 1);
    assert!(idx.files.contains_key("sample.ts"));
}

mod layout;
mod merge;
mod model_kind;
mod retriever;

/// #93: a git index reloaded from the cache (its source is a URL, with nothing
/// on disk to read) reports the sizes captured from the clone.
#[test]
fn git_index_reloaded_from_cache_keeps_file_sizes() {
    use crate::indexing::index::{load_or_build_index, LoadOrBuildOptions};
    let repo = tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(repo.path())
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .ok()
    };
    let Some(output) = run(&["init", "-q"]) else {
        return; // git unavailable — skip rather than fail.
    };
    if !output.status.success() {
        return;
    }
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "Test"]);
    run(&["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("a.ts"), "export const x = 1\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-q", "-m", "initial"]);

    let home = tempdir().unwrap();
    let url = format!("file://{}", repo.path().display());
    let opts = LoadOrBuildOptions {
        base_dir: Some(home.path().join(".csp")),
        ..Default::default()
    };
    let built = load_or_build_index(&url, &opts).unwrap();
    assert_eq!(built.file_sizes.get("a.ts"), Some(19));
    // The source is gone too, so a hit can't read anything off disk.
    std::fs::remove_dir_all(repo.path()).unwrap();

    let reloaded = load_or_build_index(&url, &opts).unwrap();
    assert_eq!(reloaded.root.as_deref(), Some(url.as_str()));
    assert_eq!(reloaded.file_sizes.get("a.ts"), Some(19));
}

fn with_definitions(mut chunk: Chunk, definitions: Option<Vec<(&str, &str, u32)>>) -> Chunk {
    chunk.definitions = definitions.map(|defs| {
        defs.into_iter()
            .map(|(name, kind, line)| crate::types::Definition {
                name: name.to_string(),
                kind: kind.to_string(),
                line,
            })
            .collect()
    });
    chunk
}

#[test]
fn save_load_roundtrip_preserves_definitions() {
    // All three states survive: not extracted, extracted but empty, and some.
    let chunks = vec![
        with_definitions(make_chunk("a.ts", 1, 10, Some("typescript"), "A"), None),
        with_definitions(make_chunk("b.py", 1, 5, Some("python"), "B"), Some(vec![])),
        with_definitions(
            make_chunk("c.py", 1, 5, Some("python"), "class Foo: pass"),
            Some(vec![("Foo", "class", 1), ("bar", "function", 3)]),
        ),
    ];
    let idx = build_index(chunks.clone());
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    let definitions: Vec<_> = loaded
        .chunks
        .iter()
        .map(|c| c.definitions.clone())
        .collect();
    let expected: Vec<_> = chunks.iter().map(|c| c.definitions.clone()).collect();
    assert_eq!(definitions, expected);
    assert_eq!(loaded.chunks, chunks);

    // `definitions` is an extra key in chunks.json, never part of the
    // `ChunkDict` fields: the entry without definitions has no such key.
    let raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("chunks.json")).unwrap())
            .unwrap();
    assert!(raw[0].get("definitions").is_none());
    assert_eq!(raw[1]["definitions"], serde_json::json!([]));
    assert_eq!(
        raw[2]["definitions"][0],
        serde_json::json!({ "name": "Foo", "kind": "class", "line": 1 })
    );
}

#[test]
fn load_rejects_malformed_definitions() {
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let path = dir.path().join("chunks.json");
    let mut raw: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    raw[0]["definitions"] = serde_json::json!([{ "name": 1 }]);
    std::fs::write(&path, raw.to_string()).unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("definitions"), "{err}");
}

#[test]
fn load_rejects_a_schema_5_index() {
    // An explicit index written by csp 0.1.16 (schema 5) keeps today's error.
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let manifest_path = dir.path().join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    value["schemaVersion"] = serde_json::json!(5);
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert_eq!(
        err,
        format!("Index schema version mismatch: expected {INDEX_SCHEMA_VERSION}, got 5")
    );
}

#[test]
fn load_rejects_a_schema_6_index() {
    // An explicit index written before call-graph facts (schema 6) keeps the
    // mismatch error rather than loading without edges (#132).
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "A")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let manifest_path = dir.path().join("manifest.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    value["schemaVersion"] = serde_json::json!(6);
    std::fs::write(&manifest_path, value.to_string()).unwrap();
    std::fs::remove_file(dir.path().join("graph.json")).unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert_eq!(
        err,
        format!("Index schema version mismatch: expected {INDEX_SCHEMA_VERSION}, got 6")
    );
}

/// Two files: `a.py` defines `main`, which calls `helper` from `b.py`.
fn graph_fixture() -> (Vec<Chunk>, FileGraphs) {
    use crate::graph::{CallSite, FileGraph, GraphSymbol};
    let symbol = |name: &str| GraphSymbol {
        name: name.into(),
        kind: "function".into(),
        line: 1,
        start_line: 1,
        end_line: 3,
        parent: None,
        owner: None,
        declaration: false,
        signature: None,
    };
    let chunks = vec![
        with_definitions(
            make_chunk("a.py", 1, 3, Some("python"), "def main():\n    helper()\n"),
            Some(vec![("main", "function", 1)]),
        ),
        with_definitions(
            make_chunk("b.py", 1, 3, Some("python"), "def helper():\n    pass\n"),
            Some(vec![("helper", "function", 1)]),
        ),
    ];
    let graph: FileGraphs = [
        (
            "a.py".to_string(),
            FileGraph {
                symbols: vec![symbol("main")],
                calls: vec![CallSite {
                    name: "helper".into(),
                    line: 2,
                    caller: Some(0),
                    qualifier: None,
                    qualified_only: false,
                }],
                imports: vec!["b".into()],
                ..FileGraph::default()
            },
        ),
        (
            "b.py".to_string(),
            FileGraph {
                symbols: vec![symbol("helper")],
                ..FileGraph::default()
            },
        ),
    ]
    .into();
    (chunks, graph)
}

#[test]
fn a_built_index_resolves_its_graph_and_a_fixture_has_none() {
    let (chunks, graph) = graph_fixture();
    let idx = build_index_with_graph(chunks.clone(), graph);
    assert_eq!(idx.call_graph.edges().len(), 1);
    assert!(build_index(chunks).call_graph.is_empty());
}

#[test]
fn search_attaches_covering_tests_without_changing_the_ranking() {
    use crate::graph::{CallSite, FileGraph, GraphSymbol};
    let (mut chunks, mut graph) = graph_fixture();
    // `a.py` becomes a test file whose `main` calls `helper` in `b.py`.
    let test_chunk = Chunk {
        file_path: "tests/test_a.py".into(),
        ..chunks.remove(0)
    };
    chunks.insert(0, test_chunk);
    let mut facts = graph.remove("a.py").unwrap();
    facts.test = true;
    graph.insert("tests/test_a.py".into(), facts);
    let _ = (CallSite::clone, GraphSymbol::clone, FileGraph::default);

    let with_graph = build_index_with_graph(chunks.clone(), graph);
    let without = build_index(chunks);
    let options = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let ranked = with_graph.search("helper main", &options);
    let plain = without.search("helper main", &options);
    let strip = |results: &[SearchResult]| -> Vec<(String, f64)> {
        results
            .iter()
            .map(|r| (r.chunk.file_path.clone(), r.score))
            .collect()
    };
    assert_eq!(strip(&ranked), strip(&plain));
    assert!(plain.iter().all(|r| r.covering_test.is_none()));
    let covered: Vec<_> = ranked
        .iter()
        .map(|r| (r.chunk.file_path.as_str(), r.covering_test.clone()))
        .collect();
    for (path, test) in covered {
        match path {
            "b.py" => {
                let test = test.expect("b.py is reached by test_a.py");
                assert_eq!(
                    (test.file_path.as_str(), test.start_line, test.end_line),
                    ("tests/test_a.py", 1, 3)
                );
            }
            _ => assert!(test.is_none(), "{path}"),
        }
    }
}

#[test]
fn save_load_roundtrip_preserves_graph_facts_and_edges() {
    let (chunks, graph) = graph_fixture();
    let idx = build_index_with_graph(chunks, graph.clone());
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(loaded.graph, graph);
    assert_eq!(loaded.call_graph.edges(), idx.call_graph.edges());
}

#[test]
fn load_rejects_a_missing_or_malformed_graph_file() {
    let (chunks, graph) = graph_fixture();
    let idx = build_index_with_graph(chunks, graph);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    std::fs::write(dir.path().join("graph.json"), "[1]").unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("graph.json"), "{err}");
    std::fs::remove_file(dir.path().join("graph.json")).unwrap();
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(
        err.starts_with("Missing:") && err.contains("graph.json"),
        "{err}"
    );
}

#[test]
fn find_related_excludes_a_seed_rebuilt_without_definitions() {
    // An SDK or MCP seed comes back through `ChunkDict`, which carries no
    // definitions; it must still match (and so exclude) its indexed copy.
    let chunks = vec![
        with_definitions(
            make_chunk("a.ts", 1, 10, Some("typescript"), "seed chunk"),
            Some(vec![("seed", "function", 1)]),
        ),
        make_chunk("a.ts", 11, 20, Some("typescript"), "companion 1"),
    ];
    let idx = build_index(chunks.clone());
    let seed = crate::types::chunk_from_dict(
        &serde_json::to_value(crate::types::chunk_to_dict(&chunks[0])).unwrap(),
    )
    .unwrap();
    assert_eq!(seed.definitions, None);
    let opts = QueryOptions {
        top_k: Some(5),
        ..Default::default()
    };
    let results = idx.find_related(&seed, &opts);
    assert!(!results.is_empty());
    assert!(!results.iter().any(|r| r.chunk.same_source(&chunks[0])));
}

#[test]
fn symbol_query_results_survive_save_and_load() {
    // AC-005: the reloaded index ranks with the same definitions as the
    // fresh one. Only the extracted definitions tell the defining chunk
    // (no keyword) from the one that merely mentions `class Foo`.
    let chunks = vec![
        with_definitions(
            make_chunk(
                "tests/fixture.py",
                1,
                2,
                Some("python"),
                "SAMPLE = \"class Foo\"",
            ),
            Some(vec![]),
        ),
        with_definitions(
            make_chunk(
                "src/foo.ts",
                1,
                3,
                Some("typescript"),
                "export const Foo = () => 1",
            ),
            Some(vec![("Foo", "function", 1)]),
        ),
        make_chunk("src/other.ts", 1, 3, Some("typescript"), "unrelated"),
    ];
    let idx = build_index(chunks);
    let opts = QueryOptions {
        top_k: Some(3),
        ..Default::default()
    };
    let summary = |results: Vec<crate::search::SearchResult>| -> Vec<(String, u32, String)> {
        results
            .into_iter()
            .map(|r| {
                (
                    r.chunk.file_path,
                    r.chunk.start_line,
                    format!("{:.6}", r.score),
                )
            })
            .collect()
    };
    let fresh = summary(idx.search("Foo", &opts));
    assert_eq!(fresh[0].0, "src/foo.ts");
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(summary(loaded.search("Foo", &opts)), fresh);
}
