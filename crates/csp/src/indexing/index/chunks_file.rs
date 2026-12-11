//! `chunks.json`: the persisted chunk list.
//!
//! Each entry is a [`ChunkDict`] plus `slot`, the chunk's position among its
//! file's chunks (schema v5, #168). Line numbers can't order two chunks the
//! chunker split from one long line (minified JS): they share `startLine` and
//! `endLine`. The slot can, so a load rejects a `chunks.json` whose same-line
//! chunks were swapped.
//!
//! Schema v6 (#131) adds `definitions`, the chunk's extracted definitions, as
//! an extra key next to the [`ChunkDict`] fields: absent when they were not
//! extracted, `[]` when the chunk defines nothing. [`ChunkDict`] itself, and so
//! every CLI, MCP and SDK output, stays unchanged.

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use crate::types::{chunk_from_dict, chunk_to_dict, Chunk, ChunkDict, Definition};

#[derive(Serialize)]
struct PersistedChunk<'a> {
    #[serde(flatten)]
    chunk: ChunkDict,
    slot: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    definitions: Option<&'a [Definition]>,
}

/// Serialize `chunks` as the `chunks.json` text, numbering each file's chunks
/// from 0 in list order.
pub(crate) fn to_json(chunks: &[Chunk]) -> Result<String, String> {
    let mut next_slot: HashMap<&str, usize> = HashMap::new();
    let persisted: Vec<PersistedChunk> = chunks
        .iter()
        .map(|chunk| {
            let slot = next_slot.entry(&chunk.file_path).or_insert(0);
            let entry = PersistedChunk {
                chunk: chunk_to_dict(chunk),
                slot: *slot,
                definitions: chunk.definitions.as_deref(),
            };
            *slot += 1;
            entry
        })
        .collect();
    serde_json::to_string(&persisted).map_err(|e| e.to_string())
}

/// The chunks in `<dir>/chunks.json` and each one's persisted slot, unchecked.
pub(crate) fn read(dir: &Path) -> Result<(Vec<Chunk>, Vec<u64>), String> {
    let raw = std::fs::read_to_string(dir.join("chunks.json")).map_err(|e| e.to_string())?;
    let values: Vec<serde_json::Value> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let mut chunks = Vec::with_capacity(values.len());
    let mut slots = Vec::with_capacity(values.len());
    for value in &values {
        let mut chunk = chunk_from_dict(value).map_err(|e| e.to_string())?;
        chunk.definitions = match value.get("definitions") {
            None => None,
            Some(defs) => Some(
                serde_json::from_value::<Vec<Definition>>(defs.clone())
                    .map_err(|e| format!("`definitions` is malformed: {e}"))?,
            ),
        };
        chunks.push(chunk);
        slots.push(
            value
                .get("slot")
                .and_then(serde_json::Value::as_u64)
                .ok_or("`slot` must be a non-negative integer")?,
        );
    }
    Ok((chunks, slots))
}

/// Each chunk's slot must equal its position among its file's chunks, which
/// is what [`to_json`] wrote. A same-file reorder breaks that even when the
/// moved chunks share a `start_line`.
pub(crate) fn validate_slots(chunks: &[Chunk], slots: &[u64]) -> Result<(), String> {
    let mut next_slot: HashMap<&str, u64> = HashMap::new();
    for (chunk, &slot) in chunks.iter().zip(slots) {
        let expected = next_slot.entry(&chunk.file_path).or_insert(0);
        if slot != *expected {
            return Err(format!(
                "Chunks of {} are out of order (slot {slot} where slot {expected} belongs)",
                chunk.file_path
            ));
        }
        *expected += 1;
    }
    Ok(())
}
