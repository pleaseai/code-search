"""Generate `parity.json`: model2vec's Shimmer encodings that csp's encoder must match.

Run from the repository root, with the pinned model fetched by `csp-bench sync`:

    uv run --no-project --with 'model2vec[sparse]==0.12.1' python -I \
        crates/csp/src/indexing/shimmer/fixtures/gen_parity.py \
        ~/.csp/bench/models/minishlab--shimmer/<revision> \
        > crates/csp/src/indexing/shimmer/fixtures/parity.json

The model is loaded as semble loads it (`index/sparse_index.py`): norm_coefficient 1.0, and documents and queries
encoded with max_length=None.
"""

import json
import sys

from model2vec.sparse import SparseStaticModel

_NORM_COEFFICIENT = 1.0

TEXTS = [
    "",
    "parse",
    "def parse_header(raw: bytes) -> Header:\n    return Header.from_bytes(raw)",
    "fn load_model(path: &str) -> Result<Model, String> { StaticModel::from_pretrained(path) }",
    "class HttpClient {\n  async fetchJson(url) { const res = await fetch(url); return res.json() }\n}",
    "how does the cache decide whether an index is stale",
    "BM25 BM25 bm25 inverted index inverted index postings",
    "SELECT id, name FROM users WHERE email = ? ORDER BY created_at DESC",
    "héllo wörld — naïve café 日本語 🚀 [CLS] [SEP] [UNK] [MASK]",
    "    \t\n   ",
    "getUserById get_user_by_id GetUserByID",
    "fn main() {} main main main sparse_index sparse_index sparse_index indexing src crates",
    " ".join(["let value = compute(input);"] * 600) + " fn tail_marker_after_truncation() {}",
]


def as_pairs(row) -> list[list]:
    pairs = sorted(zip(row.indices.tolist(), row.data.tolist()))
    return [[int(token), float(weight)] for token, weight in pairs]


def main() -> None:
    model = SparseStaticModel.from_pretrained(sys.argv[1], force_download=False, norm_coefficient=_NORM_COEFFICIENT)
    cases = []
    for text in TEXTS:
        cases.append(
            {
                "text": text,
                "query": as_pairs(model.encode_query(text, max_length=None)),
                "document": as_pairs(model.encode_document(text, max_length=None)),
            }
        )
    json.dump({"model2vec": "0.12.1", "norm_coefficient": _NORM_COEFFICIENT, "cases": cases}, sys.stdout, indent=1)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
