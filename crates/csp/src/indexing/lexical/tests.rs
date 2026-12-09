use std::cell::Cell;

use super::*;
use crate::indexing::index::{CspIndex, LoadOptions, QueryOptions};
use crate::indexing::sparse_index::tests::identity_model;

#[test]
fn unloadable_model_falls_back_to_bm25_once() {
    let calls = Cell::new(0);
    let failing = |_: &str| {
        calls.set(calls.get() + 1);
        Err("offline".to_string())
    };
    let name = "csp-test/unreachable-sparse-model-fallback";
    let retriever = load_retriever_with(name, Instant::now, failing);
    assert_eq!(retriever.kind(), BM25);
    assert_eq!(retriever.model_id(), None);
    assert_eq!(retriever.empty_index().kind(), BM25);
    // Inside the retry interval the second lookup neither reloads nor re-warns.
    assert_eq!(
        load_retriever_with(name, Instant::now, failing).kind(),
        BM25
    );
    assert_eq!(calls.get(), 1);
}

#[test]
fn unloadable_model_is_retried_after_the_interval() {
    use crate::indexing::model_cache::RETRY_INTERVAL;
    let name = "csp-test/sparse-model-recovers";
    let t0 = Instant::now();
    let now = Cell::new(t0);
    let offline = |_: &str| Err("offline".to_string());
    assert_eq!(
        load_retriever_with(name, || now.get(), offline).kind(),
        BM25
    );
    let no_retry = |_: &str| -> Result<Arc<ShimmerModel>, String> {
        panic!("a failure must not be retried inside the interval")
    };
    assert_eq!(
        load_retriever_with(name, || now.get(), no_retry).kind(),
        BM25
    );

    now.set(t0 + RETRY_INTERVAL);
    let retriever = load_retriever_with(name, || now.get(), |_| Ok(identity_model()));
    assert_eq!(retriever.kind(), SHIMMER);
    // The manifest path shares the cache, so it sees the recovered model too.
    assert!(load_sparse_model(name).is_ok());
}

#[test]
fn loadable_model_gives_shimmer() {
    let name = "csp-test/identity-sparse-model";
    let retriever = load_retriever_with(name, Instant::now, |_| Ok(identity_model()));
    assert_eq!(retriever.kind(), SHIMMER);
    assert_eq!(retriever.model_id(), Some(name));
    assert_eq!(retriever.empty_index().kind(), SHIMMER);
}

#[test]
fn documents_must_match_the_index_retriever() {
    let shimmer = Retriever::Shimmer {
        model: identity_model(),
        model_id: "identity".into(),
    };
    let mut index = shimmer.empty_index();
    assert!(index
        .add_document("a", LexicalDoc::Tokens(vec!["x".into()]))
        .is_err());
    index
        .add_document("a", LexicalDoc::Weights(vec![(1, 1.0)]))
        .unwrap();
    index.set_doc_order(vec!["a".into()]).unwrap();
    assert_eq!(index.num_docs(), 1);

    let mut bm25 = Retriever::Bm25.empty_index();
    assert!(bm25.add_document("a", LexicalDoc::Weights(vec![])).is_err());
    bm25.add_document("a", Retriever::Bm25.encode_document("parse header"))
        .unwrap();
    bm25.set_doc_order(vec!["a".into()]).unwrap();
    assert!(bm25.get_scores("header", None)[0] > 0.0);
}

#[test]
fn save_removes_the_other_retrievers_file() {
    let dir = tempfile::tempdir().unwrap();
    let shimmer = Retriever::Shimmer {
        model: identity_model(),
        model_id: "identity".into(),
    };
    let exists = |kind| dir.path().join(LexicalIndex::file_name(kind)).exists();

    shimmer.empty_index().save(dir.path()).unwrap();
    assert!(exists(SHIMMER) && !exists(BM25));
    Retriever::Bm25.empty_index().save(dir.path()).unwrap();
    assert!(exists(BM25) && !exists(SHIMMER));
    shimmer.empty_index().save(dir.path()).unwrap();
    assert!(exists(SHIMMER) && !exists(BM25));
}

/// With the sparse model unavailable, indexing and search still work through BM25.
#[test]
fn search_works_through_the_bm25_fallback() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("auth.py"),
        "def verify_token(token):\n    return token == 'secret'\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("math.py"),
        "def add_numbers(a, b):\n    return a + b\n",
    )
    .unwrap();
    let retriever = load_retriever_with(
        "csp-test/unreachable-sparse-model-search",
        Instant::now,
        |_| Err("offline".to_string()),
    );
    let index =
        CspIndex::from_path_with_retriever(dir.path(), &LoadOptions::default(), None, retriever)
            .unwrap();
    assert_eq!(index.sparse_index.kind(), BM25);
    let results = index.search(
        "verify_token",
        &QueryOptions {
            top_k: Some(1),
            ..Default::default()
        },
    );
    assert_eq!(results[0].chunk.file_path, "auth.py");
}

#[test]
fn merge_rejects_mixed_retrievers() {
    let shimmer = Retriever::Shimmer {
        model: identity_model(),
        model_id: "csp-test/identity".to_string(),
    }
    .empty_index();
    let bm25 = Retriever::Bm25.empty_index();
    let err = LexicalIndex::merge(&[("a", &shimmer), ("b", &bm25)]).unwrap_err();
    assert!(err.contains("same sparse retriever"), "{err}");
    assert!(LexicalIndex::merge(&[("b", &bm25), ("a", &shimmer)]).is_err());
    assert_eq!(
        LexicalIndex::merge(&[("a", &shimmer)]).unwrap().kind(),
        SHIMMER
    );
}
