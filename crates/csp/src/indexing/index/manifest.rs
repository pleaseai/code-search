//! The persisted index manifest and its validating parser (an on-disk trust
//! boundary).

use serde::{Deserialize, Serialize};

use crate::indexing::lexical::{BM25, SHIMMER};
use crate::indexing::types::FileManifest;
use crate::types::ContentType;

/// Persisted index manifest tying the on-disk artifacts together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexManifest {
    pub schema_version: u32,
    pub content_hash: String,
    pub source_id: Option<String>,
    pub content: Vec<ContentType>,
    pub model_id: String,
    /// Runtime model implementation used to build vectors (`static` or `stub`).
    /// Absent in legacy manifests, which are conservatively treated as stale.
    pub model_kind: Option<String>,
    /// Target chunk length the index was built with. Changing it alters every
    /// chunk boundary, so a cache built with a different value must be rebuilt
    /// (mirrors semble `_metadata_matches`). `None` = built before this field
    /// existed → treated as a mismatch.
    pub chunk_size: Option<u32>,
    /// Sparse retriever the index was built with (`shimmer` or `bm25`). A cache
    /// built with one is never served as the other.
    pub retriever: Option<String>,
    /// Sparse model a `shimmer` index was built with (`None` for `bm25`).
    pub sparse_model_id: Option<String>,
    /// [`chunker_fingerprint`](crate::indexing::grammars::chunker_fingerprint)
    /// of the build that chunked the index. A cache with another (or no)
    /// fingerprint is rebuilt in full.
    pub chunker_fingerprint: Option<String>,
    /// Per-file content hash + chunk range, used for incremental reindexing
    /// (mirrors upstream metadata `files`; hash-keyed instead of `mtime_ns`).
    #[serde(default)]
    pub files: FileManifest,
    /// The cache-key inputs the entry was keyed with, recorded only when the
    /// index is saved as a global-cache entry (`load_or_build_index`). With
    /// `content`, they let `clear_orphan_indexes` recompute the entry's current
    /// key (#209). `None` for an explicit `save` and for entries written before
    /// the field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_key: Option<CacheKeyInputs>,
}

/// The cache-key inputs [`IndexManifest::cache_key`] records. Both members are
/// required: a `cacheKey` missing either is malformed, never read as "no ref".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Map<String, serde_json::Value>")]
pub struct CacheKeyInputs {
    /// The source as the key resolved it (`source_key`): a local path with its
    /// symlinks resolved, or a git URL in canonical form. Unlike `sourceId`, a
    /// local path still names the tree that was indexed after a symlink is
    /// retargeted.
    pub source: String,
    /// The `--ref` the entry was keyed with (`null` when none), even for a
    /// local source, whose build ignores it.
    #[serde(rename = "ref")]
    pub git_ref: Option<String>,
}

impl TryFrom<serde_json::Map<String, serde_json::Value>> for CacheKeyInputs {
    type Error = String;

    /// Requires `source` (a string) and `ref` (a string or `null`), so a
    /// missing `ref` can't pass as "keyed without a ref".
    fn try_from(map: serde_json::Map<String, serde_json::Value>) -> Result<Self, String> {
        let source = match map.get("source") {
            Some(serde_json::Value::String(source)) => source.clone(),
            _ => return Err("cacheKey.source must be a string".to_string()),
        };
        let git_ref = match map.get("ref") {
            Some(serde_json::Value::Null) => None,
            Some(serde_json::Value::String(git_ref)) => Some(git_ref.clone()),
            _ => return Err("cacheKey.ref must be a string or null".to_string()),
        };
        Ok(Self { source, git_ref })
    }
}

/// Parse and validate a persisted manifest (an on-disk trust boundary).
pub fn parse_manifest(raw: &serde_json::Value) -> Result<IndexManifest, String> {
    let obj = raw.as_object().ok_or("Invalid manifest: not an object")?;

    let schema_version = obj
        .get("schemaVersion")
        .and_then(serde_json::Value::as_u64)
        .ok_or("Invalid manifest: schemaVersion must be a number")?;
    let content_hash = obj
        .get("contentHash")
        .and_then(serde_json::Value::as_str)
        .ok_or("Invalid manifest: contentHash must be a string")?
        .to_string();
    let source_id = match obj.get("sourceId") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(_) => return Err("Invalid manifest: sourceId must be a string or null".to_string()),
    };
    let model_id = obj
        .get("modelId")
        .and_then(serde_json::Value::as_str)
        .ok_or("Invalid manifest: modelId must be a string")?
        .to_string();
    let model_kind = match obj.get("modelKind") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(kind)) if matches!(kind.as_str(), "static" | "stub") => {
            Some(kind.clone())
        }
        Some(_) => {
            return Err("Invalid manifest: modelKind must be 'static', 'stub', or null".to_string())
        }
    };
    // Absent/null = built before the field existed → None (treated as a cache
    // mismatch by `try_reuse`). A present-but-non-numeric value is malformed.
    let chunk_size = obj
        .get("chunkSize")
        .filter(|v| !v.is_null())
        .map(|v| {
            v.as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("Invalid manifest: chunkSize must be a u32")
        })
        .transpose()?;
    let optional_str = |key: &str| match obj.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("Invalid manifest: {key} must be a string or null")),
    };
    let retriever = optional_str("retriever")?;
    if retriever
        .as_deref()
        .is_some_and(|r| r != SHIMMER && r != BM25)
    {
        return Err("Invalid manifest: retriever must be 'shimmer', 'bm25', or null".to_string());
    }
    let sparse_model_id = optional_str("sparseModelId")?;
    let chunker_fingerprint = optional_str("chunkerFingerprint")?;
    let content_arr = obj
        .get("content")
        .and_then(serde_json::Value::as_array)
        .ok_or("Invalid manifest: content must be an array of ContentType")?;
    let mut content = Vec::with_capacity(content_arr.len());
    for item in content_arr {
        let parsed: ContentType = serde_json::from_value(item.clone())
            .map_err(|_| "Invalid manifest: content must be an array of ContentType".to_string())?;
        content.push(parsed);
    }

    let files = parse_file_manifest(obj.get("files"))?;
    let cache_key = match obj.get("cacheKey") {
        None | Some(serde_json::Value::Null) => None,
        Some(raw) => Some(
            serde_json::from_value(raw.clone())
                .map_err(|e| format!("Invalid manifest: cacheKey: {e}"))?,
        ),
    };

    Ok(IndexManifest {
        schema_version: u32::try_from(schema_version)
            .map_err(|_| "Invalid manifest: schemaVersion out of range")?,
        content_hash,
        source_id,
        content,
        model_id,
        model_kind,
        chunk_size,
        retriever,
        sparse_model_id,
        chunker_fingerprint,
        files,
        cache_key,
    })
}

/// Parse the per-file manifest. Absent/null → empty (a manifest without one
/// cannot seed an incremental rebuild); malformed → error. Deserialised through
/// `FileManifest`'s derive, the same one `save` serialises with, so the two
/// halves of the on-disk format cannot drift.
fn parse_file_manifest(raw: Option<&serde_json::Value>) -> Result<FileManifest, String> {
    let Some(raw) = raw.filter(|v| !v.is_null()) else {
        return Ok(FileManifest::new());
    };
    serde_json::from_value(raw.clone()).map_err(|e| format!("Invalid manifest: files: {e}"))
}
