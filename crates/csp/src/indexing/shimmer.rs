//! Shimmer learned sparse encoder. Port of model2vec 0.12.1
//! `sparse.py::SparseStaticModel`, loaded the way semble `index/sparse_index.py`
//! loads it (upstream #341).
//!
//! The model stores a sparse code per vocabulary token: a square CSR matrix `E`
//! (`embeddings.indptr` / `indices` / `data` in `model.safetensors`) whose
//! diagonal is each token's own code value. With `bag` a text's token counts:
//!
//! - **document**: `pooled = (bag @ E) ** 0.7 * max(bag · diag(E), 1) ** -length_exponent`,
//!   then saturated as BM25 with b = 0: `w (k1 + 1) / (w + k1)`;
//! - **query**: `sqrt(count) * diag(E) ** norm_coefficient` per token, dropping
//!   tokens whose own code value is 0.
//!
//! A query scores a document by the dot product of the two. Both sides are
//! tokenized with no length cap (upstream passes `max_length=None`), and the
//! norm coefficient is pinned to 1.0, overriding the 2.0 in `config.json`.
//!
//! Float parity: model2vec computes in `float32` (the model's dtype), and the
//! sums below accumulate in `f32` in the same order scipy does (bag tokens by
//! ascending id, each code row in stored order).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use model2vec_rs::model::StaticTokenizer;
use safetensors::{Dtype, SafeTensors};

use crate::indexing::model_cache::{LoadError, ModelCache};

/// Default sparse model (semble `DEFAULT_SPARSE_MODEL_NAME`).
pub const DEFAULT_SPARSE_MODEL_NAME: &str = "minishlab/shimmer";

/// Environment variable overriding the sparse model: a Hugging Face repo id or
/// a local model directory (semble `SEMBLE_SPARSE_MODEL_NAME`).
pub const SPARSE_MODEL_ENV: &str = "CSP_SPARSE_MODEL_NAME";

/// Query token weight exponent (semble `_NORM_COEFFICIENT`), overriding the
/// model config's `norm_coefficient`.
const NORM_COEFFICIENT: f32 = 1.0;

/// Exponent applied to the pooled document codes (model2vec `_POOL_EXPONENT`).
const POOL_EXPONENT: f32 = 0.7;

/// Files a Shimmer model directory must hold.
const MODEL_FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

/// CSR arrays: row pointers, column indices, values.
type Csr = (Vec<usize>, Vec<u32>, Vec<f32>);

/// One encoded text: `(token id, weight)` pairs, sorted by token id, with no
/// zero weights.
pub type SparseVector = Vec<(u32, f32)>;

/// The sparse model set by [`SPARSE_MODEL_ENV`], or [`DEFAULT_SPARSE_MODEL_NAME`].
pub fn resolve_sparse_model_name() -> String {
    std::env::var(SPARSE_MODEL_ENV)
        .ok()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_SPARSE_MODEL_NAME.to_string())
}

/// A loaded Shimmer model.
pub struct ShimmerModel {
    tokenizer: Option<StaticTokenizer>,
    /// CSR row pointers: token `t`'s code is `[indptr[t], indptr[t + 1])`.
    indptr: Vec<usize>,
    indices: Vec<u32>,
    data: Vec<f32>,
    /// Each token's own code value (`E[t, t]`, 0 when absent).
    diagonal: Vec<f32>,
    /// `diagonal ** NORM_COEFFICIENT` where the diagonal is positive, else 0.
    query_weights: Vec<f32>,
    k1: f64,
    length_exponent: f64,
}

impl std::fmt::Debug for ShimmerModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShimmerModel")
            .field("dim", &self.dim())
            .field("nnz", &self.data.len())
            .field("k1", &self.k1)
            .field("length_exponent", &self.length_exponent)
            .finish()
    }
}

impl ShimmerModel {
    /// Build a model from a CSR code matrix of shape `rows × rows`. Rows are
    /// put in canonical form (indices sorted, duplicates summed), as model2vec
    /// does. Errors on a malformed matrix or negative / non-finite codes.
    pub fn from_csr(
        tokenizer: Option<StaticTokenizer>,
        indptr: Vec<usize>,
        indices: Vec<u32>,
        data: Vec<f32>,
        k1: f64,
        length_exponent: f64,
    ) -> Result<Self, String> {
        let rows = indptr.len().checked_sub(1).ok_or("empty indptr")?;
        if indptr[0] != 0
            || indptr.windows(2).any(|w| w[0] > w[1])
            || indptr[rows] != indices.len()
            || indices.len() != data.len()
        {
            return Err("sparse codes are not a valid CSR matrix".into());
        }
        if indices.iter().any(|&i| i as usize >= rows) {
            return Err("sparse codes must be square, with one latent per token".into());
        }
        if data.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("sparse codes must be finite and non-negative".into());
        }
        let k1_valid = k1.is_finite() && k1 > 0.0;
        if !k1_valid || !length_exponent.is_finite() {
            return Err(format!(
                "invalid k1 ({k1}) or length_exponent ({length_exponent})"
            ));
        }
        if let Some(tok) = &tokenizer {
            if tok.vocab_size() > rows {
                return Err(format!(
                    "tokenizer has {} tokens but the sparse codes have {rows} rows",
                    tok.vocab_size()
                ));
            }
        }

        let (indptr, indices, data) = canonicalize(&indptr, &indices, &data);
        let mut diagonal = vec![0f32; rows];
        for (t, slot) in diagonal.iter_mut().enumerate() {
            let row = &indices[indptr[t]..indptr[t + 1]];
            if let Ok(pos) = row.binary_search(&(t as u32)) {
                *slot = data[indptr[t] + pos];
            }
        }
        let query_weights = diagonal
            .iter()
            .map(|&d| {
                if d > 0.0 {
                    d.powf(NORM_COEFFICIENT)
                } else {
                    0.0
                }
            })
            .collect();
        Ok(Self {
            tokenizer,
            indptr,
            indices,
            data,
            diagonal,
            query_weights,
            k1,
            length_exponent,
        })
    }

    /// Load a model from a local directory or a Hugging Face repo id (through
    /// the hub cache `model2vec-rs` uses for the dense model).
    pub fn from_pretrained(name: &str) -> Result<Self, String> {
        let files = resolve_files(name)?;
        let read =
            |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
        let tokenizer = StaticTokenizer::from_bytes(read(&files[1])?)
            .map_err(|e| format!("tokenizer.json: {e}"))?;
        let config: serde_json::Value =
            serde_json::from_slice(&read(&files[0])?).map_err(|e| format!("config.json: {e}"))?;
        let param = |key: &str| {
            config
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .ok_or_else(|| format!("config.json has no numeric `{key}`"))
        };
        let (k1, length_exponent) = (param("k1")?, param("length_exponent")?);
        let (indptr, indices, data) = read_csr(&read(&files[2])?)?;
        Self::from_csr(Some(tokenizer), indptr, indices, data, k1, length_exponent)
    }

    /// Vocabulary size (the code matrix is `dim × dim`).
    pub fn dim(&self) -> usize {
        self.diagonal.len()
    }

    fn token_ids(&self, text: &str) -> Vec<u32> {
        match &self.tokenizer {
            Some(tok) => tok.tokenize(text, None),
            None => Vec::new(),
        }
    }

    /// Encode a document (model2vec `encode_document(text, max_length=None)`).
    pub fn encode_document(&self, text: &str) -> SparseVector {
        self.encode_document_ids(&self.token_ids(text))
    }

    /// Encode a query (model2vec `encode_query(text, max_length=None)`).
    pub fn encode_query(&self, text: &str) -> SparseVector {
        self.encode_query_ids(&self.token_ids(text))
    }

    /// Document weights for a token-id sequence. Ids outside the vocabulary
    /// are ignored.
    pub fn encode_document_ids(&self, ids: &[u32]) -> SparseVector {
        let bag = self.bag_of(ids);
        let mut length = 0f32;
        for &(t, count) in &bag {
            length += count * self.diagonal[t as usize];
        }
        let length_norm = length.max(1.0).powf(-self.length_exponent as f32);

        let mut pooled: HashMap<u32, f32> = HashMap::new();
        for &(t, count) in &bag {
            let (start, end) = (self.indptr[t as usize], self.indptr[t as usize + 1]);
            for (&k, &code) in self.indices[start..end].iter().zip(&self.data[start..end]) {
                *pooled.entry(k).or_insert(0.0) += count * code;
            }
        }
        let k1 = self.k1 as f32;
        let k1_plus_one = (self.k1 + 1.0) as f32;
        let mut out: SparseVector = pooled
            .into_iter()
            .filter(|&(_, sum)| sum != 0.0)
            .map(|(k, sum)| {
                let w = sum.powf(POOL_EXPONENT) * length_norm;
                (k, w * k1_plus_one / (w + k1))
            })
            .collect();
        out.sort_unstable_by_key(|&(k, _)| k);
        out
    }

    /// Query weights for a token-id sequence. Ids outside the vocabulary are
    /// ignored.
    pub fn encode_query_ids(&self, ids: &[u32]) -> SparseVector {
        self.bag_of(ids)
            .into_iter()
            .map(|(t, count)| (t, count.sqrt() * self.query_weights[t as usize]))
            .filter(|&(_, w)| w != 0.0)
            .collect()
    }
}

impl ShimmerModel {
    /// [`bag_of`] over the ids inside this model's vocabulary.
    fn bag_of(&self, ids: &[u32]) -> Vec<(u32, f32)> {
        let dim = self.dim();
        bag_of(ids)
            .into_iter()
            .filter(|&(t, _)| (t as usize) < dim)
            .collect()
    }
}

/// Token counts by ascending token id (scipy's canonical bag).
fn bag_of(ids: &[u32]) -> Vec<(u32, f32)> {
    let mut counts: BTreeMap<u32, f32> = BTreeMap::new();
    for &id in ids {
        *counts.entry(id).or_insert(0.0) += 1.0;
    }
    counts.into_iter().collect()
}

/// Sort each row's indices and sum duplicate entries (scipy `sum_duplicates`).
fn canonicalize(indptr: &[usize], indices: &[u32], data: &[f32]) -> Csr {
    let mut out_ptr = Vec::with_capacity(indptr.len());
    let mut out_idx = Vec::with_capacity(indices.len());
    let mut out_val = Vec::with_capacity(data.len());
    out_ptr.push(0);
    for w in indptr.windows(2) {
        let mut row: Vec<(u32, f32)> = indices[w[0]..w[1]]
            .iter()
            .copied()
            .zip(data[w[0]..w[1]].iter().copied())
            .collect();
        row.sort_by_key(|&(i, _)| i);
        for (i, v) in row {
            if out_idx.len() > *out_ptr.last().expect("non-empty") && out_idx.last() == Some(&i) {
                *out_val.last_mut().expect("parallel to indices") += v;
            } else {
                out_idx.push(i);
                out_val.push(v);
            }
        }
        out_ptr.push(out_idx.len());
    }
    (out_ptr, out_idx, out_val)
}

/// Read the CSR arrays model2vec stores in `model.safetensors`.
fn read_csr(bytes: &[u8]) -> Result<Csr, String> {
    let tensors = SafeTensors::deserialize(bytes).map_err(|e| format!("model.safetensors: {e}"))?;
    let tensor = |name: &str, dtype: Dtype| {
        let view = tensors.tensor(name).map_err(|_| {
            format!("model.safetensors has no `{name}`; is this a dense model rather than a sparse one?")
        })?;
        if view.dtype() != dtype {
            return Err(format!(
                "`{name}` is {:?}, expected {dtype:?}",
                view.dtype()
            ));
        }
        Ok(view.data())
    };
    let indptr = tensor("embeddings.indptr", Dtype::I64)?
        .chunks_exact(8)
        .map(|b| usize::try_from(i64::from_le_bytes(b.try_into().expect("8 bytes"))))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "`embeddings.indptr` has a negative entry".to_string())?;
    let indices = tensor("embeddings.indices", Dtype::I32)?
        .chunks_exact(4)
        .map(|b| u32::try_from(i32::from_le_bytes(b.try_into().expect("4 bytes"))))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "`embeddings.indices` has a negative entry".to_string())?;
    let data = tensor("embeddings.data", Dtype::F32)?
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")))
        .collect();
    Ok((indptr, indices, data))
}

/// `[config.json, tokenizer.json, model.safetensors]` for a local directory or
/// a hub repo id.
fn resolve_files(name: &str) -> Result<Vec<PathBuf>, String> {
    let dir = Path::new(name);
    if dir.exists() {
        let files: Vec<PathBuf> = MODEL_FILES.iter().map(|f| dir.join(f)).collect();
        if let Some(missing) = files.iter().find(|f| !f.is_file()) {
            return Err(format!("missing {}", missing.display()));
        }
        return Ok(files);
    }
    let api = hf_hub::api::sync::Api::new().map_err(|e| format!("hf-hub API init failed: {e}"))?;
    let repo = api.model(name.to_string());
    MODEL_FILES
        .iter()
        .map(|f| {
            repo.get(f)
                .map_err(|e| format!("could not download {f} from the Hugging Face Hub: {e}"))
        })
        .collect()
}

/// Loaded models (and recent load failures) by name, so an offline process
/// makes one download attempt per retry interval rather than one per index
/// operation (see [`ModelCache`]).
static MODEL_CACHE: LazyLock<ModelCache<Arc<ShimmerModel>>> = LazyLock::new(ModelCache::new);

/// Load (and cache) a Shimmer model by name.
pub fn load_sparse_model(name: &str) -> Result<Arc<ShimmerModel>, String> {
    load_sparse_model_with(name, Instant::now, |name| {
        ShimmerModel::from_pretrained(name).map(Arc::new)
    })
    .map_err(|e| e.message)
}

/// [`load_sparse_model`] with an injectable clock and loader, reporting whether
/// a failure is fresh (this lookup ran the loader) or remembered.
pub(crate) fn load_sparse_model_with(
    name: &str,
    now: impl Fn() -> Instant,
    load: impl FnOnce(&str) -> Result<Arc<ShimmerModel>, String>,
) -> Result<Arc<ShimmerModel>, LoadError> {
    MODEL_CACHE.get_or_load(name, now, load)
}

/// Register `model` under `name` so offline tests can load a Shimmer index
/// through the same path as a real model.
#[cfg(test)]
pub(crate) fn register_test_model(name: &str, model: Arc<ShimmerModel>) {
    MODEL_CACHE.insert(name, model);
}

#[cfg(test)]
mod tests;
