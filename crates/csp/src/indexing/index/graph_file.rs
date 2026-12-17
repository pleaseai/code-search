//! `graph.json`: the persisted per-file call-graph facts (schema v7, #132; v8 adds qualifiers, owners and aliases, v9 receiver bindings, #275),
//! keyed by indexed path like the `files` manifest. Resolved edges are not
//! persisted: they depend on other files' symbols, so they are rebuilt from
//! these facts on every load.

use std::path::Path;

use crate::graph::FileGraphs;

pub(crate) const FILE_NAME: &str = "graph.json";

pub(crate) fn write(dir: &Path, graph: &FileGraphs) -> Result<(), String> {
    let json = serde_json::to_string(graph).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(FILE_NAME), json).map_err(|e| e.to_string())
}

pub(crate) fn read(dir: &Path) -> Result<FileGraphs, String> {
    let raw = std::fs::read_to_string(dir.join(FILE_NAME)).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| format!("`{FILE_NAME}` is malformed: {e}"))
}
