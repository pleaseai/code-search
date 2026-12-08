//! `load_from_disk` against the manifest's `modelKind` (#166). Offline, the
//! fixture's model id (`test-model`) resolves to the stub embedder; the reverse
//! direction (stub vectors, real query model) is covered in `model_kind.rs`,
//! since a real Model2Vec model can't be built without network access.

use super::*;

/// Save a stub-built fixture, then rewrite its manifest's `modelKind`.
fn save_with_model_kind(kind: serde_json::Value) -> tempfile::TempDir {
    let idx = build_index(vec![make_chunk("a.ts", 1, 10, Some("typescript"), "x")]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let path = dir.path().join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest["modelKind"] = kind;
    std::fs::write(&path, manifest.to_string()).unwrap();
    dir
}

/// Real-model vectors are not served with stub query vectors: the load fails
/// and says why and how to fix it.
#[test]
fn load_from_disk_rejects_a_static_index_with_a_stub_query_model() {
    let dir = save_with_model_kind(serde_json::json!("static"));
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("built with the static embedder"), "{err}");
    assert!(err.contains("query model is stub"), "{err}");
    assert!(err.contains("could not be loaded"), "{err}");
    assert!(err.contains("rebuild it with `csp index`"), "{err}");
}

/// A manifest that doesn't record the model kind can't be checked, so it loads.
#[test]
fn load_from_disk_skips_the_check_without_model_kind() {
    let dir = save_with_model_kind(serde_json::Value::Null);
    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(loaded.model.kind(), "stub");
}
