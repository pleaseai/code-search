//! Unit tests for the build and merge dispatch (no JS runtime needed).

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

#[test]
fn merge_parts_prefixes_paths_and_lists_sources_in_merge_order() {
    let root = tempfile::tempdir().unwrap();
    let mut parts = Vec::new();
    // `/b/alpha` sorts after `/a/zeta`, so the merge lists `zeta` first.
    for (parent, name) in [("b", "alpha"), ("a", "zeta")] {
        let dir = root.path().join(parent).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.ts"), "export function greet() {}\n").unwrap();
        let source = dir.to_string_lossy().into_owned();
        let index = build_from_path(&source, None).unwrap();
        parts.push((source, Arc::new(index)));
    }
    let alpha = Arc::clone(&parts[0].1);

    let merged = merge_parts(parts.clone()).unwrap();
    assert_eq!(
        merged.sources().keys().collect::<Vec<_>>(),
        ["zeta", "alpha"]
    );
    let mut files: Vec<&str> = merged
        .inner
        .chunks
        .iter()
        .map(|c| c.file_path.as_str())
        .collect();
    files.sort_unstable();
    assert_eq!(files, ["alpha/m.ts", "zeta/m.ts"]);
    // The parts are cloned, not consumed.
    assert_eq!(alpha.chunks[0].file_path, "m.ts");

    let saved = merged.save(
        root.path().join("saved").to_string_lossy().into_owned(),
        None,
    );
    assert!(saved.unwrap_err().reason.contains("cannot be saved"));
    assert!(merge_parts(Vec::new()).is_err());
    let twice = vec![parts[0].clone(), parts[0].clone()];
    let err = merge_parts(twice).err().unwrap();
    assert!(err.contains("more than once"), "{err}");
}
