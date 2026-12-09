//! Unit tests for the `indexDir` build dispatch (no JS runtime needed).

use super::*;

fn options_with_index_dir(dir: &Path) -> Option<LoadOptions> {
    Some(LoadOptions {
        model_path: None,
        content: None,
        index_dir: Some(dir.to_string_lossy().into_owned()),
    })
}

#[test]
fn from_path_with_index_dir_reuses_unchanged_files() {
    let src = tempfile::tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "function alpha() { return 1 }\n").unwrap();
    std::fs::write(src.path().join("b.ts"), "function beta() { return 2 }\n").unwrap();
    let out = tempfile::tempdir().unwrap();
    let src_path = src.path().to_str().unwrap();

    // No index in `out` yet → full build, then persist it as the seed.
    let mut first = build_from_path(src_path, options_with_index_dir(out.path())).unwrap();
    // A sentinel can only survive the rebuild by being reused from the seed.
    let a = first
        .chunks
        .iter_mut()
        .find(|c| c.file_path == "a.ts")
        .unwrap();
    a.content.push_str("/*reused*/");
    first.save(out.path(), None).unwrap();

    std::fs::write(src.path().join("b.ts"), "function beta() { return 22 }\n").unwrap();
    let seeded = build_from_path(src_path, options_with_index_dir(out.path())).unwrap();
    let plain = build_from_path(src_path, None).unwrap();

    let content = |idx: &CoreIndex, file: &str| {
        idx.chunks
            .iter()
            .find(|c| c.file_path == file)
            .unwrap()
            .content
            .clone()
    };
    assert!(content(&seeded, "a.ts").ends_with("/*reused*/"));
    assert!(content(&seeded, "b.ts").contains("22"));
    assert!(!content(&plain, "a.ts").ends_with("/*reused*/"));
}

#[test]
fn from_git_rejects_index_dir_before_cloning() {
    let out = tempfile::tempdir().unwrap();
    let err = build_from_git(
        "https://invalid.example/never-cloned.git",
        options_with_index_dir(out.path()),
        None,
    )
    .unwrap_err();
    assert!(err.contains("indexDir"), "{err}");
}
