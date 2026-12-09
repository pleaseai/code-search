use super::*;

/// Identity codes over a 4-token vocabulary: each token's code is itself.
pub(crate) fn identity_model() -> Arc<ShimmerModel> {
    Arc::new(
        ShimmerModel::from_csr(
            None,
            vec![0, 1, 2, 3, 4],
            vec![0, 1, 2, 3],
            vec![1.0; 4],
            0.2,
            0.4,
        )
        .unwrap(),
    )
}

fn ids(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| s.to_string()).collect()
}

/// An index over three documents: `a` has token 0, `b` tokens 0 and 1, `c` token 2.
fn three_docs() -> SparseIndex {
    let mut index = SparseIndex::new(identity_model());
    index.add_encoded("a", vec![(0, 1.0)]).unwrap();
    index.add_encoded("b", vec![(0, 0.5), (1, 2.0)]).unwrap();
    index.add_encoded("c", vec![(2, 3.0)]).unwrap();
    index.set_doc_order(ids(&["a", "b", "c"])).unwrap();
    index
}

#[test]
fn scores_are_query_document_dot_products() {
    let index = three_docs();
    let scores = index.get_scores_encoded(&[(0, 2.0), (1, 1.0)], None);
    assert_eq!(scores, vec![2.0, 3.0, 0.0]);
}

#[test]
fn mask_zeroes_unselected_documents() {
    let index = three_docs();
    let scores = index.get_scores_encoded(&[(0, 1.0)], Some(&[0, 1, 1]));
    assert_eq!(scores, vec![0.0, 0.5, 0.0]);
}

#[test]
fn duplicate_ids_are_rejected() {
    let mut index = three_docs();
    assert!(index.add_encoded("a", vec![]).is_err(), "already indexed");
    index.add_encoded("d", vec![]).unwrap();
    assert!(index.add_encoded("d", vec![]).is_err(), "already pending");
    assert!(
        index.add_encoded("e", vec![(9, 1.0)]).is_err(),
        "outside the vocabulary"
    );
}

#[test]
fn remove_and_add_renumber_to_the_new_order() {
    let mut index = three_docs();
    index.remove_document("a");
    index.remove_document("missing");
    index.add_encoded("d", vec![(0, 4.0)]).unwrap();
    index.set_doc_order(ids(&["d", "c", "b"])).unwrap();
    assert_eq!(index.doc_order(), ids(&["d", "c", "b"]).as_slice());
    assert_eq!(
        index.get_scores_encoded(&[(0, 1.0)], None),
        vec![4.0, 0.0, 0.5]
    );
    assert_eq!(
        index.get_scores_encoded(&[(2, 1.0)], None),
        vec![0.0, 3.0, 0.0]
    );
}

#[test]
fn removing_a_pending_document_unqueues_it() {
    let mut index = three_docs();
    index.add_encoded("d", vec![(0, 4.0)]).unwrap();
    index.remove_document("d");
    index.set_doc_order(ids(&["a", "b", "c"])).unwrap();
    assert_eq!(index.num_docs(), 3);
}

#[test]
fn set_doc_order_is_strict() {
    let mut index = three_docs();
    for bad in [
        ids(&["a", "b"]),
        ids(&["a", "b", "c", "d"]),
        ids(&["a", "a", "b"]),
        ids(&["a", "b", "x"]),
    ] {
        assert!(index.set_doc_order(bad.clone()).is_err(), "{bad:?}");
    }
    // A rejected order leaves the index untouched.
    assert_eq!(
        index.get_scores_encoded(&[(0, 2.0)], None),
        vec![2.0, 1.0, 0.0]
    );

    index.remove_document("c");
    assert!(
        index.set_doc_order(ids(&["a", "b", "c"])).is_err(),
        "c was removed"
    );
    index.set_doc_order(ids(&["b", "a"])).unwrap();
}

#[test]
fn negative_or_non_finite_weights_are_rejected() {
    let mut index = three_docs();
    for w in [f32::NAN, f32::INFINITY, -1.0] {
        assert!(index.add_encoded("d", vec![(0, w)]).is_err(), "weight {w}");
    }

    let dir = tempfile::tempdir().unwrap();
    three_docs().save(dir.path()).unwrap();
    let path = dir.path().join(SPARSE_INDEX_FILE);
    let mut bytes = std::fs::read(&path).unwrap();
    // The weights close the file, so the last four bytes are the last weight.
    let last = bytes.len() - 4;
    for w in [f32::NAN, f32::NEG_INFINITY, -1.0] {
        bytes[last..].copy_from_slice(&w.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert!(
            SparseIndex::load(dir.path(), identity_model()).is_err(),
            "weight {w}"
        );
    }
}

#[test]
fn save_and_load_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let index = three_docs();
    index.save(dir.path()).unwrap();
    let loaded = SparseIndex::load(dir.path(), identity_model()).unwrap();
    assert_eq!(loaded.doc_order(), index.doc_order());
    let query = [(0, 1.0), (1, 1.0), (2, 1.0)];
    assert_eq!(
        loaded.get_scores_encoded(&query, None),
        index.get_scores_encoded(&query, None)
    );

    // The loaded index keeps the incremental contract.
    let mut loaded = loaded;
    loaded.remove_document("b");
    loaded.set_doc_order(ids(&["c", "a"])).unwrap();
    assert_eq!(loaded.get_scores_encoded(&query, None), vec![3.0, 1.0]);
}

#[test]
fn save_refuses_unapplied_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut index = three_docs();
    index.add_encoded("d", vec![]).unwrap();
    assert!(index.save(dir.path()).is_err());
}

#[test]
fn load_rejects_truncated_corrupt_or_foreign_files() {
    let dir = tempfile::tempdir().unwrap();
    three_docs().save(dir.path()).unwrap();
    let path = dir.path().join(SPARSE_INDEX_FILE);
    let bytes = std::fs::read(&path).unwrap();

    std::fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
    assert!(
        SparseIndex::load(dir.path(), identity_model()).is_err(),
        "truncated"
    );

    let mut trailing = bytes.clone();
    trailing.push(0);
    std::fs::write(&path, &trailing).unwrap();
    assert!(
        SparseIndex::load(dir.path(), identity_model()).is_err(),
        "trailing bytes"
    );

    let mut wrong_magic = bytes.clone();
    wrong_magic[0] = b'X';
    std::fs::write(&path, &wrong_magic).unwrap();
    assert!(
        SparseIndex::load(dir.path(), identity_model()).is_err(),
        "magic"
    );

    std::fs::write(&path, &bytes).unwrap();
    let other_vocab = Arc::new(
        ShimmerModel::from_csr(None, vec![0, 1, 2], vec![0, 1], vec![1.0; 2], 0.2, 0.4).unwrap(),
    );
    assert!(
        SparseIndex::load(dir.path(), other_vocab).is_err(),
        "vocabulary"
    );
    assert!(SparseIndex::load(dir.path(), identity_model()).is_ok());
}

// --- merge (upstream `SparseIndex.merge`) ---

fn encoded(model: &Arc<ShimmerModel>, docs: &[(&str, Vec<(u32, f32)>)]) -> SparseIndex {
    let mut index = SparseIndex::new(model.clone());
    for (id, weights) in docs {
        index.add_encoded(id, weights.clone()).unwrap();
    }
    index
        .set_doc_order(docs.iter().map(|(id, _)| id.to_string()).collect())
        .unwrap();
    index
}

#[test]
fn merge_matches_single_corpus() {
    // Port of upstream `test_merge_matches_single_corpus`.
    let model = identity_model();
    let single = encoded(
        &model,
        &[
            ("l/a", vec![(0, 1.0), (1, 0.5)]),
            ("l/b", vec![(0, 2.0)]),
            ("r/c", vec![(2, 3.0), (0, 0.25)]),
        ],
    );
    let left = encoded(
        &model,
        &[("a", vec![(0, 1.0), (1, 0.5)]), ("b", vec![(0, 2.0)])],
    );
    let right = encoded(&model, &[("c", vec![(2, 3.0), (0, 0.25)])]);
    let merged = SparseIndex::merge(&[("l", &left), ("r", &right)]).unwrap();

    assert_eq!(merged.doc_order(), single.doc_order());
    let q = [(0, 1.0), (2, 0.5)];
    assert_eq!(
        merged.get_scores_encoded(&q, None),
        single.get_scores_encoded(&q, None)
    );
}

#[test]
fn merge_rejects_unapplied_changes_other_models_and_repeated_ids() {
    let model = identity_model();
    let left = encoded(&model, &[("a", vec![(0, 1.0)])]);
    let mut pending = encoded(&model, &[("b", vec![(1, 1.0)])]);
    pending.add_encoded("c", vec![(2, 1.0)]).unwrap();
    assert!(SparseIndex::merge(&[("l", &left), ("p", &pending)]).is_err());

    // Same vocabulary, but a separately loaded model: its weights can't be
    // scored with `left`'s.
    let same_dim = encoded(&identity_model(), &[("b", vec![(1, 1.0)])]);
    let err = SparseIndex::merge(&[("l", &left), ("s", &same_dim)]).unwrap_err();
    assert!(err.contains("same sparse model"), "{err}");

    // The same label twice would repeat "l/a".
    let err = SparseIndex::merge(&[("l", &left), ("l", &left)]).unwrap_err();
    assert!(err.contains("repeat a document id"), "{err}");

    let wider = Arc::new(
        ShimmerModel::from_csr(None, vec![0, 1, 2], vec![0, 1], vec![1.0; 2], 0.2, 0.4).unwrap(),
    );
    let other = SparseIndex::new(wider);
    assert!(SparseIndex::merge(&[("l", &left), ("o", &other)]).is_err());
    assert!(SparseIndex::merge(&[]).is_err());
}
