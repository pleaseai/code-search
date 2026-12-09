//! Inverted index over learned sparse document weights. Port of semble
//! `index/sparse_index.py::SparseIndex` (upstream #341).
//!
//! Postings are stored sorted by token: token `t`'s postings are
//! `[offsets[t], offsets[t + 1])` of the parallel `docs` / `weights` arrays,
//! where `docs` are positions in the document order. The incremental contract
//! is upstream's (ADR-0005): `add_document` queues a document, `remove_document`
//! drops one, and `set_doc_order` applies both and renumbers the postings to
//! the new order, refusing an order that does not list every indexed document
//! exactly once.
//!
//! Unlike upstream, documents can be queued already encoded
//! ([`SparseIndex::add_encoded`]) so csp's parallel per-file indexing phase
//! does the encoding. Persistence is a csp-native little-endian binary,
//! `sparse_index.bin`, in place of upstream's `sparse_index/index.npz`.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;

use crate::indexing::shimmer::{ShimmerModel, SparseVector};

/// File name of a persisted sparse index inside an index directory.
pub const SPARSE_INDEX_FILE: &str = "sparse_index.bin";

const MAGIC: &[u8; 8] = b"CSPSPIX\0";
const FORMAT_VERSION: u32 = 1;

/// Incremental inverted index of Shimmer document weights.
#[derive(Clone)]
pub struct SparseIndex {
    model: Arc<ShimmerModel>,
    doc_order: Vec<String>,
    /// Indexed chunk id → its position in `doc_order` (removed ids are absent).
    positions: HashMap<String, u32>,
    offsets: Vec<usize>,
    docs: Vec<u32>,
    weights: Vec<f32>,
    /// Added documents' weights, applied by `set_doc_order`.
    pending: IndexMap<String, SparseVector>,
}

impl std::fmt::Debug for SparseIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SparseIndex")
            .field("docs", &self.doc_order.len())
            .field("postings", &self.docs.len())
            .field("pending", &self.pending.len())
            .finish()
    }
}

impl SparseIndex {
    /// An empty index scored with `model`.
    pub fn new(model: Arc<ShimmerModel>) -> Self {
        let offsets = vec![0; model.dim() + 1];
        Self {
            model,
            doc_order: Vec::new(),
            positions: HashMap::new(),
            offsets,
            docs: Vec::new(),
            weights: Vec::new(),
            pending: IndexMap::new(),
        }
    }

    /// The model documents and queries are encoded with.
    pub fn model(&self) -> &Arc<ShimmerModel> {
        &self.model
    }

    fn vocab_size(&self) -> usize {
        self.offsets.len() - 1
    }

    /// Encode and queue one document, rejecting a duplicate chunk id.
    pub fn add_document(&mut self, chunk_id: &str, text: &str) -> Result<(), String> {
        let weights = self.model.encode_document(text);
        self.add_encoded(chunk_id, weights)
    }

    /// Queue one document already encoded with this index's model.
    pub fn add_encoded(&mut self, chunk_id: &str, weights: SparseVector) -> Result<(), String> {
        if self.positions.contains_key(chunk_id) || self.pending.contains_key(chunk_id) {
            return Err(format!("chunk_id already indexed: {chunk_id}"));
        }
        if weights
            .iter()
            .any(|&(t, _)| t as usize >= self.vocab_size())
        {
            return Err(format!(
                "document {chunk_id} has a token outside the vocabulary"
            ));
        }
        if weights.iter().any(|&(_, w)| !valid_weight(w)) {
            return Err(format!(
                "document {chunk_id} has a negative or non-finite weight"
            ));
        }
        self.pending.insert(chunk_id.to_string(), weights);
        Ok(())
    }

    /// Remove a document; no-op when `chunk_id` is not indexed.
    pub fn remove_document(&mut self, chunk_id: &str) {
        if self.positions.remove(chunk_id).is_none() {
            self.pending.shift_remove(chunk_id);
        }
    }

    /// Apply queued additions and removals and set the order `get_scores`
    /// output is aligned to. Errors unless `chunk_ids` lists every indexed
    /// document exactly once.
    pub fn set_doc_order(&mut self, chunk_ids: Vec<String>) -> Result<(), String> {
        let target: HashMap<&str, u32> = chunk_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i as u32))
            .collect();
        let indexed = self.positions.len() + self.pending.len();
        if target.len() != chunk_ids.len()
            || target.len() != indexed
            || !self
                .positions
                .keys()
                .chain(self.pending.keys())
                .all(|id| target.contains_key(id.as_str()))
        {
            return Err("Document order must list every indexed document exactly once".into());
        }

        // Existing postings renumbered to their new position; removed documents
        // map to `None` and are dropped.
        let mut renumber: Vec<Option<u32>> = vec![None; self.doc_order.len()];
        for (chunk_id, &old) in &self.positions {
            renumber[old as usize] = Some(target[chunk_id.as_str()]);
        }
        let mut entries: Vec<(u32, u32, f32)> = Vec::with_capacity(self.docs.len());
        for t in 0..self.vocab_size() {
            for p in self.offsets[t]..self.offsets[t + 1] {
                if let Some(doc) = renumber[self.docs[p] as usize] {
                    entries.push((t as u32, doc, self.weights[p]));
                }
            }
        }
        for (chunk_id, weights) in &self.pending {
            let doc = target[chunk_id.as_str()];
            entries.extend(weights.iter().map(|&(t, w)| (t, doc, w)));
        }
        // Stable: within a token, existing postings keep their order and added
        // documents follow in insertion order (upstream's stable argsort).
        entries.sort_by_key(|&(t, _, _)| t);
        let vocab = self.vocab_size();
        self.replace(chunk_ids, vocab, entries);
        Ok(())
    }

    fn replace(&mut self, doc_order: Vec<String>, vocab: usize, entries: Vec<(u32, u32, f32)>) {
        let mut offsets = vec![0usize; vocab + 1];
        for &(t, _, _) in &entries {
            offsets[t as usize + 1] += 1;
        }
        for t in 0..vocab {
            offsets[t + 1] += offsets[t];
        }
        self.docs = entries.iter().map(|&(_, d, _)| d).collect();
        self.weights = entries.iter().map(|&(_, _, w)| w).collect();
        self.offsets = offsets;
        self.positions = doc_order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i as u32))
            .collect();
        self.doc_order = doc_order;
        self.pending.clear();
    }

    /// Combine indexes into one corpus, prefixing every chunk id with its
    /// part's label (`"{label}/{chunk_id}"`). Port of upstream
    /// `SparseIndex.merge`: each part's postings keep their weights, renumbered
    /// past the documents of the parts before it, so the merged index scores
    /// exactly like one built over all documents. Scored with the first part's
    /// model. Errors on no parts, a part with unapplied changes, parts loaded
    /// with another model (upstream takes the largest vocabulary; csp refuses,
    /// since only one sparse model can score the merged postings — the
    /// `Retriever::matches` rule), or a repeated merged id.
    pub fn merge(parts: &[(&str, &SparseIndex)]) -> Result<Self, String> {
        let Some((_, first)) = parts.first() else {
            return Err("No sparse indexes to merge".into());
        };
        let vocab = first.vocab_size();
        let mut doc_order = Vec::with_capacity(parts.iter().map(|(_, p)| p.num_docs()).sum());
        let mut entries: Vec<(u32, u32, f32)> =
            Vec::with_capacity(parts.iter().map(|(_, p)| p.docs.len()).sum());
        for (label, part) in parts {
            if !Arc::ptr_eq(&part.model, &first.model) {
                return Err("Sparse indexes to merge must use the same sparse model".into());
            }
            if !part.pending.is_empty() || part.positions.len() != part.doc_order.len() {
                return Err("sparse index has unapplied changes; call set_doc_order first".into());
            }
            let start = doc_order.len() as u32;
            for t in 0..vocab {
                for p in part.offsets[t]..part.offsets[t + 1] {
                    entries.push((t as u32, part.docs[p] + start, part.weights[p]));
                }
            }
            doc_order.extend(part.doc_order.iter().map(|id| format!("{label}/{id}")));
        }
        // A repeated label (or one containing `/`) could collide; `replace`
        // would then keep only the last position of a repeated id.
        let unique: HashSet<&str> = doc_order.iter().map(String::as_str).collect();
        if unique.len() != doc_order.len() {
            return Err("Merged sparse index would repeat a document id".into());
        }
        // Stable, like upstream's argsort over the concatenated parts: within a
        // token, postings stay in part order.
        entries.sort_by_key(|&(t, _, _)| t);
        let mut index = Self::new(first.model.clone());
        index.replace(doc_order, vocab, entries);
        Ok(index)
    }

    /// The current document order (aligned with `get_scores` output).
    pub fn doc_order(&self) -> &[String] {
        &self.doc_order
    }

    /// Number of entries in the document order — the length of `get_scores`.
    pub fn num_docs(&self) -> usize {
        self.doc_order.len()
    }

    /// Score every document against `query`, aligned with the document order.
    /// Positions with `weight_mask[i] == 0` score 0.
    pub fn get_scores(&self, query: &str, weight_mask: Option<&[u8]>) -> Vec<f32> {
        self.get_scores_encoded(&self.model.encode_query(query), weight_mask)
    }

    /// [`get_scores`](Self::get_scores) for a query already encoded with
    /// [`ShimmerModel::encode_query`].
    pub fn get_scores_encoded(&self, query: &[(u32, f32)], weight_mask: Option<&[u8]>) -> Vec<f32> {
        let mut scores = vec![0f32; self.doc_order.len()];
        for &(t, weight) in query {
            let Some(range) = self.offsets.get(t as usize..t as usize + 2) else {
                continue;
            };
            for p in range[0]..range[1] {
                scores[self.docs[p] as usize] += weight * self.weights[p];
            }
        }
        if let Some(mask) = weight_mask {
            for (i, score) in scores.iter_mut().enumerate() {
                if mask.get(i).copied().unwrap_or(0) == 0 {
                    *score = 0.0;
                }
            }
        }
        scores
    }

    /// Persist the index to `dir/sparse_index.bin`, creating `dir` if needed.
    /// Pending changes must have been applied with `set_doc_order`.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        if !self.pending.is_empty() || self.positions.len() != self.doc_order.len() {
            return Err(invalid(
                "sparse index has unapplied changes; call set_doc_order first",
            ));
        }
        std::fs::create_dir_all(dir)?;
        let mut out = Vec::with_capacity(32 + self.docs.len() * 8 + self.offsets.len() * 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.vocab_size() as u64).to_le_bytes());
        out.extend_from_slice(&(self.doc_order.len() as u64).to_le_bytes());
        out.extend_from_slice(&(self.docs.len() as u64).to_le_bytes());
        for id in &self.doc_order {
            out.extend_from_slice(&(id.len() as u64).to_le_bytes());
            out.extend_from_slice(id.as_bytes());
        }
        for &o in &self.offsets {
            out.extend_from_slice(&(o as u64).to_le_bytes());
        }
        for &d in &self.docs {
            out.extend_from_slice(&d.to_le_bytes());
        }
        for &w in &self.weights {
            out.extend_from_slice(&w.to_le_bytes());
        }
        std::fs::write(dir.join(SPARSE_INDEX_FILE), out)
    }

    /// Load an index persisted with [`save`](Self::save), to be scored with
    /// `model`. Errors when the file is truncated or inconsistent, or was built
    /// over a different vocabulary size than `model`'s.
    pub fn load(dir: &Path, model: Arc<ShimmerModel>) -> std::io::Result<Self> {
        let bytes = std::fs::read(dir.join(SPARSE_INDEX_FILE))?;
        let mut r = Reader {
            bytes: &bytes,
            pos: 0,
        };
        if r.take(8)? != MAGIC || r.u32()? != FORMAT_VERSION {
            return Err(invalid("Unsupported sparse index format"));
        }
        let vocab = r.len()?;
        let (n_docs, n_postings) = (r.len()?, r.len()?);
        if vocab != model.dim() {
            return Err(invalid(
                "Sparse index vocabulary does not match the sparse model",
            ));
        }
        let mut doc_order = Vec::with_capacity(n_docs.min(bytes.len()));
        for _ in 0..n_docs {
            let len = r.len()?;
            let id =
                std::str::from_utf8(r.take(len)?).map_err(|_| invalid("non-UTF-8 chunk id"))?;
            doc_order.push(id.to_string());
        }
        let offsets = (0..=vocab)
            .map(|_| r.len())
            .collect::<std::io::Result<Vec<_>>>()?;
        let docs = (0..n_postings)
            .map(|_| r.u32())
            .collect::<std::io::Result<Vec<_>>>()?;
        let weights = (0..n_postings)
            .map(|_| r.u32().map(f32::from_bits))
            .collect::<std::io::Result<Vec<_>>>()?;
        let unique: HashSet<&str> = doc_order.iter().map(String::as_str).collect();
        if r.pos != bytes.len()
            || unique.len() != doc_order.len()
            || offsets[0] != 0
            || offsets.windows(2).any(|w| w[0] > w[1])
            || offsets[vocab] != n_postings
            || docs.iter().any(|&d| d as usize >= n_docs)
            || weights.iter().any(|&w| !valid_weight(w))
        {
            return Err(invalid(
                "Persisted sparse index document state is inconsistent",
            ));
        }
        let mut index = Self::new(model);
        index.positions = doc_order
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i as u32))
            .collect();
        index.doc_order = doc_order;
        index.offsets = offsets;
        index.docs = docs;
        index.weights = weights;
        Ok(index)
    }
}

/// Shimmer weights are saturated pooled codes: finite and non-negative.
fn valid_weight(w: f32) -> bool {
    w.is_finite() && w >= 0.0
}

fn invalid(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

/// Bounds-checked little-endian reader over a persisted index.
struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> std::io::Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len());
        let end = end.ok_or_else(|| invalid("Persisted sparse index is truncated"))?;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u32(&mut self) -> std::io::Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn len(&mut self) -> std::io::Result<usize> {
        let raw = u64::from_le_bytes(self.take(8)?.try_into().expect("8 bytes"));
        usize::try_from(raw).map_err(|_| invalid("Persisted sparse index length is out of range"))
    }
}

#[cfg(test)]
pub(crate) mod tests;
