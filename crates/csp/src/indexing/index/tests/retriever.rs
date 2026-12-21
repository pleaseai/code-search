//! A Shimmer index through save / load, on a synthetic identity model
//! registered under a test name so `load_from_disk` can resolve it.

use super::*;
use crate::indexing::lexical::SHIMMER;
use crate::indexing::shimmer::register_test_model;
use crate::indexing::sparse_index::tests::identity_model;

/// A Shimmer-built index persists `sparse_index.bin` and reloads as Shimmer,
/// with the sparse model recorded in the manifest.
#[test]
fn shimmer_index_round_trips_through_disk() {
    let model_id = "csp-test/identity-roundtrip";
    register_test_model(model_id, identity_model());
    let retriever = Retriever::Shimmer {
        model: identity_model(),
        model_id: model_id.to_string(),
    };
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "export const alpha = 1\n").unwrap();
    let idx =
        CspIndex::from_path_with_retriever(src.path(), &LoadOptions::default(), None, retriever)
            .unwrap();

    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    assert!(dir.path().join("sparse_index.bin").exists());
    assert!(!dir.path().join("bm25.json").exists());
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["schemaVersion"], INDEX_SCHEMA_VERSION);
    assert_eq!(manifest["retriever"], "shimmer");
    assert_eq!(manifest["sparseModelId"], model_id);

    let loaded = CspIndex::load_from_disk(dir.path()).unwrap();
    assert_eq!(loaded.sparse_index.kind(), SHIMMER);
    assert_eq!(loaded.sparse_model_id.as_deref(), Some(model_id));
    assert_eq!(
        loaded.sparse_index.doc_order(),
        idx.sparse_index.doc_order()
    );
}
