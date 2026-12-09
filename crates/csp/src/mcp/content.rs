//! Per-call content selection for the MCP tools (`code | docs | config | all`).

use crate::types::ContentType;

/// Every content type in canonical (enum) order — the expansion of `all` and
/// the ordering used to normalize cache keys.
const ALL_CONTENT: [ContentType; 3] = [ContentType::Code, ContentType::Docs, ContentType::Config];

/// Per-call content selection accepted by the MCP tools (`code | docs | config
/// | all`). Mirrors upstream semble's `ContentSelection` literal (#247).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "cli", derive(schemars::JsonSchema))]
#[serde(rename_all = "lowercase")]
pub enum ContentSelection {
    Code,
    Docs,
    Config,
    All,
}

/// Canonical form of a content list — delegates to [`ContentType::normalize`],
/// the single normalizer the on-disk cache key also derives from.
pub fn normalize_content(content: &[ContentType]) -> Vec<ContentType> {
    ContentType::normalize(content)
}

/// Resolve a per-call `content` selection to exact index content types:
/// `None` → the server's configured default, `All` → every type, otherwise the
/// single named type (mirrors upstream `_resolve_content_selection`).
pub fn resolve_content_selection(
    selection: Option<ContentSelection>,
    default_content: &[ContentType],
) -> Vec<ContentType> {
    match selection {
        None => normalize_content(default_content),
        Some(ContentSelection::All) => ALL_CONTENT.to_vec(),
        Some(ContentSelection::Code) => vec![ContentType::Code],
        Some(ContentSelection::Docs) => vec![ContentType::Docs],
        Some(ContentSelection::Config) => vec![ContentType::Config],
    }
}

#[cfg(test)]
mod tests;
