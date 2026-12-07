use super::*;

/// 3-token vocabulary. Token 2 has no own code value, so queries drop it.
fn tiny_model() -> ShimmerModel {
    ShimmerModel::from_csr(
        None,
        vec![0, 2, 3, 4],
        vec![0, 1, 1, 0],
        vec![2.0, 1.0, 0.5, 1.0],
        0.2,
        0.4,
    )
    .expect("valid model")
}

fn close(actual: f32, expected: f64) -> bool {
    (f64::from(actual) - expected).abs() <= 1e-6 * expected.abs().max(1.0)
}

fn saturate(w: f64) -> f64 {
    w * 1.2 / (w + 0.2)
}

#[test]
fn document_pools_codes_normalises_length_and_saturates() {
    let model = tiny_model();
    // bag {0: 2, 2: 1}; length = 2·2 + 1·0 = 4; pooled = {0: 2·2 + 1·1, 1: 2·1}.
    let encoded = model.encode_document_ids(&[0, 2, 0]);
    let norm = 4f64.powf(-0.4);
    let expected = [
        (0, saturate(5f64.powf(0.7) * norm)),
        (1, saturate(2f64.powf(0.7) * norm)),
    ];
    assert_eq!(encoded.len(), expected.len());
    for ((t, w), (et, ew)) in encoded.iter().zip(expected) {
        assert_eq!(*t, et);
        assert!(close(*w, ew), "token {t}: {w} vs {ew}");
    }
}

#[test]
fn short_document_length_is_floored_at_one() {
    let model = tiny_model();
    // length = 0.5 < 1, so the length norm is 1.
    let encoded = model.encode_document_ids(&[1]);
    assert_eq!(encoded.len(), 1);
    assert!(close(encoded[0].1, saturate(0.5f64.powf(0.7))));
}

#[test]
fn query_weights_sqrt_counts_and_drops_zero_diagonal_tokens() {
    let model = tiny_model();
    let encoded = model.encode_query_ids(&[0, 2, 1, 0]);
    assert_eq!(encoded.len(), 2, "token 2 has a zero own code value");
    assert_eq!(encoded[0].0, 0);
    assert!(close(encoded[0].1, 2f64.sqrt() * 2.0));
    assert_eq!(encoded[1].0, 1);
    assert!(close(encoded[1].1, 0.5));
}

#[test]
fn empty_inputs_encode_to_nothing() {
    let model = tiny_model();
    assert!(model.encode_document_ids(&[]).is_empty());
    assert!(model.encode_query_ids(&[]).is_empty());
    assert!(model.encode_document("no tokenizer").is_empty());
}

#[test]
fn ids_outside_the_vocabulary_are_ignored() {
    let model = tiny_model();
    assert_eq!(
        model.encode_document_ids(&[0, 2, 0, 99]),
        model.encode_document_ids(&[0, 2, 0])
    );
    assert_eq!(
        model.encode_query_ids(&[0, 2, 1, 0, 3, 99]),
        model.encode_query_ids(&[0, 2, 1, 0])
    );
}

#[test]
fn rows_are_canonicalised() {
    // Row 0 lists column 1 twice and out of order: summed and sorted.
    let model = ShimmerModel::from_csr(
        None,
        vec![0, 3, 3],
        vec![1, 0, 1],
        vec![1.0, 3.0, 2.0],
        0.2,
        0.4,
    )
    .unwrap();
    assert_eq!(model.indptr, vec![0, 2, 2]);
    assert_eq!(model.indices, vec![0, 1]);
    assert_eq!(model.data, vec![3.0, 3.0]);
    assert_eq!(model.diagonal, vec![3.0, 0.0]);
}

#[test]
fn rejects_malformed_codes() {
    let bad = |indptr: Vec<usize>, indices: Vec<u32>, data: Vec<f32>| {
        ShimmerModel::from_csr(None, indptr, indices, data, 0.2, 0.4).is_err()
    };
    assert!(
        bad(vec![0, 1], vec![1], vec![1.0]),
        "column outside a square matrix"
    );
    assert!(bad(vec![0, 1], vec![0], vec![-1.0]), "negative code");
    assert!(bad(vec![0, 1], vec![0], vec![f32::NAN]), "non-finite code");
    assert!(bad(vec![0, 2], vec![0], vec![1.0]), "indptr past the data");
    assert!(ShimmerModel::from_csr(None, vec![0, 1], vec![0], vec![1.0], 0.0, 0.4).is_err());
}

/// The pinned model directory, or the hub id when unset.
fn parity_model() -> ShimmerModel {
    let name = std::env::var("CSP_SHIMMER_MODEL_DIR")
        .unwrap_or_else(|_| DEFAULT_SPARSE_MODEL_NAME.to_string());
    ShimmerModel::from_pretrained(&name).expect("load Shimmer")
}

/// csp's encoder matches model2vec 0.12.1 on `fixtures/parity.json` (generated
/// by `fixtures/gen_parity.py`). Needs the real model: run with
/// `CSP_SHIMMER_MODEL_DIR=~/.csp/bench/models/minishlab--shimmer/<rev>
/// cargo test -p code-search-please -- --ignored shimmer_matches_model2vec`.
#[test]
#[ignore = "network: downloads minishlab/shimmer from Hugging Face"]
fn shimmer_matches_model2vec_parity_fixture() {
    let model = parity_model();
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/parity.json")).unwrap();
    let parse = |v: &serde_json::Value| -> Vec<(u32, f64)> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_u64().unwrap() as u32, p[1].as_f64().unwrap()))
            .collect()
    };
    for case in fixture["cases"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        for (side, actual) in [
            ("query", model.encode_query(text)),
            ("document", model.encode_document(text)),
        ] {
            let expected = parse(&case[side]);
            let label = format!("{side} of {:?}", &text[..text.len().min(40)]);
            assert_eq!(
                actual.iter().map(|p| p.0).collect::<Vec<_>>(),
                expected.iter().map(|p| p.0).collect::<Vec<_>>(),
                "{label}: tokens differ"
            );
            for ((_, a), (t, e)) in actual.iter().zip(&expected) {
                assert!(
                    (f64::from(*a) - e).abs() <= 1e-5 * e.abs().max(1e-3),
                    "{label}: token {t}: {a} vs {e}"
                );
            }
        }
    }
}
