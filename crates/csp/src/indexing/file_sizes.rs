//! Per-file sizes feeding the `file_chars` side of token-savings telemetry
//! (`crate::stats`).
//!
//! The indexer records each file's size in bytes (upstream `st_size`) in the
//! per-file manifest (`FileManifestEntry::chars`, persisted in
//! `manifest.json`), so sizes always
//! describe the indexed content and need no I/O at search time — also for a
//! git index reloaded from cache or a local source that has since moved
//! (#93). Upstream semble recomputes them eagerly from the source tree in
//! `SembleIndex.__init__`.

use std::collections::HashMap;

use crate::indexing::types::FileManifest;

/// File sizes in bytes per repo-relative file path, captured at build time.
#[derive(Debug, Default, Clone)]
pub struct FileSizes {
    captured: HashMap<String, u64>,
    /// A merged index's parts: `"{label}/{path}"` resolves through the sizes of
    /// the part labelled `label` (see `CspIndex::merge`).
    parts: Vec<(String, FileSizes)>,
}

impl FileSizes {
    /// No sizes available — telemetry records `file_chars` as 0.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Sizes keyed by repo-relative path.
    pub fn captured(sizes: HashMap<String, u64>) -> Self {
        Self {
            captured: sizes,
            ..Self::default()
        }
    }

    /// The sizes a file manifest records. A file whose entry has none (an
    /// index written before sizes were persisted) has no size, so it
    /// contributes 0 `file_chars`.
    pub fn from_manifest(files: &FileManifest) -> Self {
        Self::captured(
            files
                .iter()
                .filter_map(|(path, entry)| entry.chars.map(|chars| (path.clone(), chars)))
                .collect(),
        )
    }

    /// Sizes of a merged index: `"{label}/{path}"` is looked up as `path` in
    /// the part labelled `label`, like upstream copies each part's size map
    /// under the label prefix.
    pub fn merged(parts: Vec<(String, FileSizes)>) -> Self {
        Self {
            parts,
            ..Self::default()
        }
    }

    /// Character count for `file_path`: captured, else the merged part
    /// labelled by its first segment. `None` when unknown.
    pub fn get(&self, file_path: &str) -> Option<u64> {
        if let Some(size) = self.captured.get(file_path) {
            return Some(*size);
        }
        self.parts.iter().find_map(|(label, sizes)| {
            let path = file_path.strip_prefix(label.as_str())?.strip_prefix('/')?;
            sizes.get(path)
        })
    }

    /// `true` when any size is known.
    pub fn is_available(&self) -> bool {
        !self.captured.is_empty() || self.parts.iter().any(|(_, sizes)| sizes.is_available())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::indexing::types::FileManifestEntry;

    fn entry(chars: Option<u64>) -> FileManifestEntry {
        FileManifestEntry {
            hash: "h".to_string(),
            start: 0,
            count: 1,
            missing_grammar: None,
            chars,
        }
    }

    #[test]
    fn captured_serves_known_paths_only() {
        let sizes = FileSizes::captured([("a.ts".to_string(), 7u64)].into_iter().collect());

        assert!(sizes.is_available());
        assert_eq!(sizes.get("a.ts"), Some(7));
        assert_eq!(sizes.get("b.ts"), None);
    }

    #[test]
    fn from_manifest_skips_entries_without_a_size() {
        let files: FileManifest = [
            ("a.ts".to_string(), entry(Some(7))),
            ("old.ts".to_string(), entry(None)),
        ]
        .into_iter()
        .collect();
        let sizes = FileSizes::from_manifest(&files);

        assert_eq!(sizes.get("a.ts"), Some(7));
        assert_eq!(sizes.get("old.ts"), None);
    }

    #[test]
    fn merged_resolves_label_prefixed_paths() {
        let part = FileSizes::captured([("a.ts".to_string(), 3u64)].into_iter().collect());
        let sizes = FileSizes::merged(vec![("repo".to_string(), part)]);

        assert!(sizes.is_available());
        assert_eq!(sizes.get("repo/a.ts"), Some(3));
        assert_eq!(sizes.get("a.ts"), None);
        assert_eq!(sizes.get("other/a.ts"), None);
    }

    #[test]
    fn empty_is_not_available() {
        let sizes = FileSizes::empty();

        assert!(!sizes.is_available());
        assert_eq!(sizes.get("a.ts"), None);
    }
}
