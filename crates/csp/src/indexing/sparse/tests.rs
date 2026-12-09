use super::*;

fn chunk(file_path: &str, content: &str) -> Chunk {
    Chunk {
        content: content.to_string(),
        file_path: file_path.to_string(),
        start_line: 1,
        end_line: 1,
        language: None,
    }
}

fn docs(input: &[&[&str]]) -> Vec<Vec<String>> {
    input
        .iter()
        .map(|d| d.iter().map(|s| s.to_string()).collect())
        .collect()
}

fn query(tokens: &[&str]) -> Vec<String> {
    tokens.iter().map(|s| s.to_string()).collect()
}

// --- enrich_for_sparse (mirrors src/indexing/sparse.test.ts) ---

#[test]
fn enrich_appends_repeated_stem_and_dir_parts() {
    assert_eq!(
        enrich_for_sparse(&chunk("src/utils/format.ts", "hello world")),
        "hello world format format format src utils"
    );
}

#[test]
fn enrich_trims_to_last_3_dir_parts() {
    assert_eq!(
        enrich_for_sparse(&chunk("a/b/c/d/foo.py", "x")),
        "x foo foo foo b c d"
    );
}

#[test]
fn enrich_handles_top_level_file() {
    assert_eq!(enrich_for_sparse(&chunk("foo.py", "x")), "x foo foo foo ");
}

#[test]
fn enrich_drops_dot_segments() {
    assert_eq!(
        enrich_for_sparse(&chunk("./a/b/foo.ts", "x")),
        "x foo foo foo a b"
    );
}

#[test]
fn enrich_normalizes_backslashes() {
    assert_eq!(
        enrich_for_sparse(&chunk("src\\utils\\format.ts", "hello world")),
        "hello world format format format src utils"
    );
}

// --- selector_to_mask ---

#[test]
fn selector_builds_mask() {
    let mask = selector_to_mask(Some(&[0, 2, 5]), 6).unwrap();
    assert_eq!(mask, vec![1, 0, 1, 0, 0, 1]);
}

#[test]
fn selector_none_returns_none() {
    assert_eq!(selector_to_mask(None, 6), None);
}

#[test]
fn selector_ignores_out_of_bounds() {
    let mask = selector_to_mask(Some(&[0, 10]), 3).unwrap();
    assert_eq!(mask, vec![1, 0, 0]);
}

// --- Bm25Index ---

#[test]
fn ranks_docs_with_query_term_higher() {
    let index = Bm25Index::build(&docs(&[&["hello", "world"], &["hello"], &["world"]]));
    let scores = index.get_scores(&query(&["hello"]), None);
    assert_eq!(scores.len(), 3);
    assert!(scores[0] > 0.0);
    assert!(scores[1] > 0.0);
    assert_eq!(scores[2], 0.0);
}

#[test]
fn zero_scores_for_unknown_tokens() {
    let index = Bm25Index::build(&docs(&[&["hello"], &["world"]]));
    assert_eq!(index.get_scores(&query(&["unknown"]), None), vec![0.0, 0.0]);
}

#[test]
fn empty_corpus_yields_empty_scores() {
    let index = Bm25Index::build(&docs(&[]));
    assert_eq!(index.get_scores(&query(&["anything"]), None).len(), 0);
}

#[test]
fn empty_query_yields_zero_scores() {
    let index = Bm25Index::build(&docs(&[&["hello"], &["world"]]));
    assert_eq!(index.get_scores(&[], None), vec![0.0, 0.0]);
}

#[test]
fn weight_mask_zeros_masked_docs() {
    let index = Bm25Index::build(&docs(&[&["hello", "world"], &["hello"], &["world"]]));
    let scores = index.get_scores(&query(&["hello"]), Some(&[1, 0, 1]));
    assert!(scores[0] > 0.0);
    assert_eq!(scores[1], 0.0);
    assert_eq!(scores[2], 0.0);
}

#[test]
fn full_mask_matches_baseline() {
    let index = Bm25Index::build(&docs(&[&["hello", "world"], &["hello"], &["world"]]));
    let baseline = index.get_scores(&query(&["hello"]), None);
    let masked = index.get_scores(&query(&["hello"]), Some(&[1, 1, 1]));
    assert_eq!(masked, baseline);
}

/// #97: a repeated query term is weighted by its query count, as upstream
/// `BM25.get_scores` does (`query_tf`). Expected scores come from running
/// upstream's last BM25 scorer (`src/semble/index/bm25.py` at `22a6c4c^`) on
/// this corpus, times csp's Lucene `(k1 + 1) = 2.5` numerator.
#[test]
fn repeated_query_terms_are_weighted_by_query_frequency() {
    let index = Bm25Index::build(&docs(&[
        &["handler", "x"],
        &["error", "x"],
        &["error", "y"],
        &["z", "w"],
    ]));
    let ranked = |q: &[&str]| {
        let scores = index.get_scores(&query(q), None);
        let mut order: Vec<usize> = (0..scores.len()).collect();
        order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]).then(a.cmp(&b)));
        (scores, order)
    };
    let close = |got: &[f32], upstream: [f32; 4]| {
        for (g, u) in got.iter().zip(upstream) {
            assert!((g - u * 2.5).abs() < 1e-5, "{got:?} vs {upstream:?} x 2.5");
        }
    };

    // Upstream: [0.4815891, 0.2772589, 0.2772589, 0.0], order [0, 1, 2, 3].
    let (scores, order) = ranked(&["error", "handler"]);
    close(&scores, [0.481_589_1, 0.277_258_9, 0.277_258_9, 0.0]);
    assert_eq!(order, [0, 1, 2, 3]);

    // Upstream: [0.4815891, 0.5545177, 0.5545177, 0.0], order [1, 2, 0, 3].
    // De-duplicating the query would keep the order above.
    let (scores, order) = ranked(&["error", "error", "handler"]);
    close(&scores, [0.481_589_1, 0.554_517_7, 0.554_517_7, 0.0]);
    assert_eq!(order, [1, 2, 0, 3]);
}

// --- save / load (T014) ---

#[test]
fn save_load_round_trips_scores() {
    let index = Bm25Index::build(&docs(&[
        &["hello", "world"],
        &["hello"],
        &["world", "world"],
    ]));
    let dir = tempfile::tempdir().unwrap();
    index.save(dir.path()).unwrap();

    let loaded = Bm25Index::load(dir.path()).unwrap();
    assert_eq!(loaded.num_docs(), index.num_docs());
    for q in [
        query(&["hello"]),
        query(&["world"]),
        query(&["hello", "world"]),
    ] {
        assert_eq!(loaded.get_scores(&q, None), index.get_scores(&q, None));
    }
}

#[test]
fn save_writes_documents_and_doc_order() {
    let index = Bm25Index::build(&docs(&[&["hello", "hello", "world"]]));
    let dir = tempfile::tempdir().unwrap();
    index.save(dir.path()).unwrap();

    let raw = std::fs::read_to_string(dir.path().join("bm25.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["version"], 2);
    assert_eq!(value["documents"]["0"]["hello"], 2);
    assert_eq!(value["documents"]["0"]["world"], 1);
    assert_eq!(value["docOrder"], serde_json::json!(["0"]));
}

#[test]
fn load_missing_file_is_err() {
    let dir = tempfile::tempdir().unwrap();
    assert!(Bm25Index::load(dir.path()).is_err());
}

// --- incremental API (mirrors upstream tests/index/test_bm25.py) ---

fn build_ids(input: &[(&str, &[&str])]) -> Bm25Index {
    let mut index = Bm25Index::new();
    for (chunk_id, tokens) in input {
        index.add_document(chunk_id, &query(tokens)).unwrap();
    }
    index
        .set_doc_order(input.iter().map(|(id, _)| id.to_string()).collect())
        .unwrap();
    index
}

fn ids(input: &[&str]) -> Vec<String> {
    input.iter().map(|id| id.to_string()).collect()
}

#[test]
fn scoring_matches_lucene_formula() {
    let index = build_ids(&[
        ("a", &["authenticate", "token"]),
        ("b", &["login", "password"]),
    ]);
    let scores = index.get_scores(&query(&["authenticate"]), None);
    // idf = ln(1 + 1.5/1.5); tf term = 1·(k1+1) / (1 + k1·(1 − b + b·dl/avgdl)) = 2.5/2.5.
    let expected = (1.0f64 + 1.5 / 1.5).ln() as f32;
    assert!(
        (scores[0] - expected).abs() < 1e-6,
        "{} vs {expected}",
        scores[0]
    );
    assert_eq!(scores[1], 0.0);
}

#[test]
fn removed_documents_stop_scoring() {
    let mut index = build_ids(&[("a", &["authenticate"]), ("b", &["login"])]);
    index.remove_document("missing");
    index.remove_document("a");
    index.set_doc_order(ids(&["b"])).unwrap();
    assert_eq!(index.get_scores(&query(&["authenticate"]), None), vec![0.0]);
    assert_eq!(index.corpus_size(), 1);
    assert_eq!(index.num_docs(), 1);
}

#[test]
fn set_doc_order_rejects_unknown_id() {
    let mut index = build_ids(&[("a", &["x"]), ("b", &["y"])]);
    assert!(index.set_doc_order(ids(&["a", "b", "c"])).is_err());
    // A removed document is unknown too.
    index.remove_document("a");
    assert!(index.set_doc_order(ids(&["a", "b"])).is_err());
}

#[test]
fn set_doc_order_rejects_missing_id() {
    let mut index = build_ids(&[("a", &["x"]), ("b", &["y"])]);
    assert!(index.set_doc_order(ids(&["b"])).is_err());
    assert!(index.set_doc_order(Vec::new()).is_err());
}

#[test]
fn set_doc_order_rejects_duplicate_id() {
    let mut index = build_ids(&[("a", &["x"]), ("b", &["y"])]);
    assert!(index.set_doc_order(ids(&["a", "a"])).is_err());
    assert!(index.set_doc_order(ids(&["a", "b", "a"])).is_err());
}

#[test]
fn rejected_doc_order_leaves_index_unchanged() {
    let mut index = build_ids(&[("a", &["x"]), ("b", &["y"])]);
    let before = index.get_scores(&query(&["x"]), None);
    assert!(index.set_doc_order(ids(&["b", "b"])).is_err());
    assert_eq!(index.doc_order(), ids(&["a", "b"]).as_slice());
    assert_eq!(index.get_scores(&query(&["x"]), None), before);
    index.set_doc_order(ids(&["b", "a"])).unwrap();
    assert_eq!(index.get_scores(&query(&["x"]), None), vec![0.0, before[0]]);
}

#[test]
fn duplicate_add_document_errors() {
    let mut index = build_ids(&[("a", &["x"])]);
    let err = index.add_document("a", &query(&["y"])).unwrap_err();
    assert!(err.contains("already indexed"));
}

#[test]
fn removed_slot_is_recycled_without_stale_postings() {
    let mut index = build_ids(&[("a", &["alpha"]), ("b", &["beta"])]);
    index.remove_document("a");
    index.add_document("c", &query(&["gamma"])).unwrap();
    index.set_doc_order(ids(&["b", "c"])).unwrap();
    assert_eq!(index.get_scores(&query(&["alpha"]), None), vec![0.0, 0.0]);
    let gamma = index.get_scores(&query(&["gamma"]), None);
    assert_eq!(gamma[0], 0.0);
    assert!(gamma[1] > 0.0);
}

#[test]
fn save_load_preserves_scores_and_doc_order() {
    let index = build_ids(&[
        ("empty", &[]),
        ("a", &["authenticate", "token"]),
        ("b", &["login", "password"]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    index.save(dir.path()).unwrap();

    let loaded = Bm25Index::load(dir.path()).unwrap();
    assert_eq!(loaded.doc_order(), index.doc_order());
    assert_eq!(
        loaded.get_scores(&query(&["authenticate"]), None),
        index.get_scores(&query(&["authenticate"]), None)
    );
}

#[test]
fn load_rejects_zero_term_frequency() {
    let index = build_ids(&[("a", &["authenticate"])]);
    let dir = tempfile::tempdir().unwrap();
    index.save(dir.path()).unwrap();
    let path = dir.path().join("bm25.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["documents"]["a"]["authenticate"] = serde_json::json!(0);
    std::fs::write(&path, value.to_string()).unwrap();

    let err = Bm25Index::load(dir.path()).unwrap_err();
    assert!(err.to_string().contains("must be positive"));
}

#[test]
fn load_rejects_inconsistent_document_order() {
    let index = build_ids(&[("a", &["authenticate"])]);
    let dir = tempfile::tempdir().unwrap();
    index.save(dir.path()).unwrap();
    let path = dir.path().join("bm25.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["docOrder"] = serde_json::json!(["other"]);
    std::fs::write(&path, value.to_string()).unwrap();

    let err = Bm25Index::load(dir.path()).unwrap_err();
    assert!(err.to_string().contains("document state"));
}

// --- merge (upstream #263 `BM25.merge`) ---

#[test]
fn merge_matches_single_corpus() {
    // Port of upstream `test_merge_matches_single_corpus`: the merged index
    // scores exactly like one built over every document with prefixed ids, so
    // IDF and the average length span both parts.
    let single = build_ids(&[
        ("l/a", &["invoice", "client"]),
        ("l/b", &["invoice", "endpoint"]),
        ("r/c", &["config", "host"]),
    ]);
    let left = build_ids(&[
        ("a", &["invoice", "client"]),
        ("b", &["invoice", "endpoint"]),
    ]);
    let right = build_ids(&[("c", &["config", "host"])]);
    let merged = Bm25Index::merge(&[("l", &left), ("r", &right)]).unwrap();

    assert_eq!(merged.doc_order(), single.doc_order());
    let q = query(&["invoice", "host"]);
    assert_eq!(merged.get_scores(&q, None), single.get_scores(&q, None));
    // "invoice" is in every left document, so it carries less IDF there alone
    // than across the merged corpus.
    let alone = left.get_scores(&query(&["invoice"]), None)[0];
    assert!(merged.get_scores(&query(&["invoice"]), None)[0] > alone);
}

#[test]
fn merge_orders_exactly_the_merged_documents() {
    // The merged order lists every carried document once, so the strict
    // `set_doc_order` accepts it and the corpus is the parts' union.
    let left = build_ids(&[("a", &["x"]), ("b", &["y"])]);
    let right = build_ids(&[("a", &["z"])]);
    let merged = Bm25Index::merge(&[("l", &left), ("r", &right)]).unwrap();
    assert_eq!(merged.corpus_size(), 3);
    assert_eq!(merged.doc_order(), ["l/a", "l/b", "r/a"]);

    // A document added but not yet ordered can't be placed: refused.
    let mut pending = build_ids(&[("a", &["x"])]);
    pending.add_document("b", &query(&["y"])).unwrap();
    assert!(Bm25Index::merge(&[("p", &pending)]).is_err());
}
