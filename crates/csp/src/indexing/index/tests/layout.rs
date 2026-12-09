//! `load_from_disk` layout validation (#160): a same-sized but reordered or
//! corrupted `chunks.json` must not load.

use super::*;

/// Build a real index (with a file manifest) over `files`, save it, and return
/// `(source dir, index dir)`.
fn saved_index(files: &[(&str, &str)]) -> (tempfile::TempDir, tempfile::TempDir) {
    let src = tempdir().unwrap();
    for (name, body) in files {
        std::fs::write(src.path().join(name), body).unwrap();
    }
    let idx = CspIndex::from_path(src.path(), &LoadOptions::default()).unwrap();
    assert!(!idx.files.is_empty());
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    (src, dir)
}

fn swap_chunks(dir: &Path, i: usize, j: usize) {
    let path = dir.join("chunks.json");
    let mut chunks: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    chunks.swap(i, j);
    std::fs::write(&path, serde_json::to_string(&chunks).unwrap()).unwrap();
}

fn read_chunk_list(dir: &Path) -> Vec<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("chunks.json")).unwrap()).unwrap()
}

#[test]
fn load_rejects_chunks_swapped_across_files() {
    let (_src, dir) = saved_index(&[
        ("a.ts", "export const alpha = 1\n"),
        ("b.ts", "export const beta = 2\n"),
    ]);
    assert_eq!(read_chunk_list(dir.path()).len(), 2);
    swap_chunks(dir.path(), 0, 1);

    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("inconsistent layout"), "{err}");
    assert!(err.contains("belong to another file"), "{err}");
}

#[test]
fn load_rejects_chunks_swapped_within_a_file() {
    let body: String = (0..12)
        .map(|i| {
            format!(
                "export function handler{i}(input: number): number {{\n  const doubled = input * {i}\n  \
                 const shifted = doubled + {i}\n  return shifted - input / 2\n}}\n\n"
            )
        })
        .collect();
    let (_src, dir) = saved_index(&[("a.ts", &body)]);
    let chunks = read_chunk_list(dir.path());
    assert!(chunks.len() >= 2, "fixture must chunk into several pieces");
    let first_line = chunks[0]["startLine"].as_u64().unwrap();
    let last = chunks.len() - 1;
    assert!(chunks[last]["startLine"].as_u64().unwrap() > first_line);
    swap_chunks(dir.path(), 0, last);

    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("out of line order"), "{err}");
}

#[test]
fn load_rejects_a_manifest_that_does_not_tile() {
    let (_src, dir) = saved_index(&[
        ("a.ts", "export const alpha = 1\n"),
        ("b.ts", "export const beta = 2\n"),
    ]);
    let manifest_path = dir.path().join("manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let start = manifest["files"]["a.ts"]["start"].as_u64().unwrap();
    manifest["files"]["a.ts"]["start"] = serde_json::json!(start + 1);
    std::fs::write(&manifest_path, manifest.to_string()).unwrap();

    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("does not tile"), "{err}");
}

/// Without a file manifest, a file whose chunks are split across the list is
/// still rejected.
#[test]
fn load_rejects_non_contiguous_chunks_without_a_manifest() {
    let idx = build_index(vec![
        make_chunk("a.ts", 1, 10, Some("typescript"), "A1"),
        make_chunk("b.ts", 1, 5, Some("typescript"), "B"),
        make_chunk("a.ts", 11, 20, Some("typescript"), "A2"),
    ]);
    assert!(idx.files.is_empty());
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();

    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("a.ts are not contiguous"), "{err}");
}

/// #168: the chunker splits one long line (minified JS) into several chunks
/// that share `startLine` and `endLine`, so line order can't tell them apart.
/// The persisted per-file slot can. Built by hand so the test needs no grammar.
#[test]
fn load_rejects_swapped_chunks_that_share_a_start_line() {
    let idx = build_index(vec![
        make_chunk("a.js", 1, 1, Some("javascript"), "function a(){return 1};"),
        make_chunk("a.js", 1, 1, Some("javascript"), "function b(){return 2};"),
        make_chunk("b.js", 1, 3, Some("javascript"), "function c(){}"),
    ]);
    let dir = tempdir().unwrap();
    idx.save(dir.path(), None).unwrap();
    let chunks = read_chunk_list(dir.path());
    let slots: Vec<_> = chunks.iter().map(|c| c["slot"].as_u64().unwrap()).collect();
    assert_eq!(slots, [0, 1, 0]);
    // The unmodified index loads: equal start lines are a valid layout.
    CspIndex::load_from_disk(dir.path()).unwrap();

    swap_chunks(dir.path(), 0, 1);
    let err = CspIndex::load_from_disk(dir.path()).unwrap_err();
    assert!(err.contains("inconsistent layout"), "{err}");
    assert!(err.contains("a.js are out of order"), "{err}");
}
