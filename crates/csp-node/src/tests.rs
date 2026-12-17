//! Unit tests for the build and merge dispatch (no JS runtime needed).

use super::*;
use std::collections::BTreeMap;

use crate::graph::*;
use csp::graph::{ImpactResult as CoreImpactResult, SymbolTarget as CoreSymbolTarget};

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

fn target(name: Option<&str>, file_path: Option<&str>, line: Option<f64>) -> SymbolTarget {
    SymbolTarget {
        name: name.map(str::to_string),
        file_path: file_path.map(str::to_string),
        line,
    }
}

#[test]
fn a_name_or_a_file_path_with_a_line_is_a_valid_target() {
    assert_eq!(
        to_core_target(target(Some("foo"), None, None)),
        Ok(CoreSymbolTarget::Name("foo".to_string()))
    );
    assert_eq!(
        to_core_target(target(None, Some("a.ts"), Some(3.0))),
        Ok(CoreSymbolTarget::Location {
            file_path: "a.ts".to_string(),
            line: 3
        })
    );
}

#[test]
fn any_other_target_combination_is_rejected() {
    for t in [
        target(None, None, None),
        target(Some("foo"), Some("a.ts"), None),
        target(Some("foo"), Some("a.ts"), Some(3.0)),
        target(Some("foo"), None, Some(3.0)),
        target(None, Some("a.ts"), None),
        target(None, None, Some(3.0)),
    ] {
        assert_eq!(
            to_core_target(t),
            Err("Pass either name, or filePath and line.".to_string())
        );
    }
}

#[test]
fn a_negative_limit_is_rejected_instead_of_wrapping() {
    assert_eq!(
        to_core_limit(Some(-1.0)),
        Err("limit must be at least 1, got -1".to_string())
    );
    assert_eq!(
        to_core_limit(Some(-1e20)),
        Err("limit must be at least 1, got -100000000000000000000".to_string())
    );
    assert_eq!(to_core_limit(Some(0.0)), Ok(Some(0)));
    assert_eq!(to_core_limit(None), Ok(None));
}

#[test]
fn a_depth_beyond_the_safe_range_gets_the_core_range_message() {
    assert_eq!(
        to_core_depth(1e20),
        Err("depth must be between 1 and 10, got 100000000000000000000".to_string())
    );
    assert_eq!(to_core_depth(3.0), Ok(3));
}

#[test]
fn an_impact_limit_above_u32_max_is_echoed_unchanged() {
    let limit = u32::MAX as usize + 6;
    let result = to_js_impact_result(CoreImpactResult {
        target: CoreSymbolTarget::Name("x".to_string()),
        depth: 1,
        min_confidence: 0.0,
        limit,
        groups: Vec::new(),
        message: None,
    });
    assert_eq!(result.limit, limit as i64);
}

#[test]
fn omitted_keys_use_the_js_field_names_in_the_core_order() {
    let omitted = BTreeMap::from([
        ("tests".to_string(), 1),
        ("callers".to_string(), 2),
        ("imported_by".to_string(), 5),
    ]);
    let mapped = to_js_omitted(omitted);
    // The core's sorted order, as the CLI prints it, so JS key order is stable.
    assert_eq!(
        mapped.into_iter().collect::<Vec<_>>(),
        vec![
            ("callers".to_string(), 2),
            ("importedBy".to_string(), 5),
            ("tests".to_string(), 1),
        ]
    );
}

#[test]
fn to_integer_accepts_whole_numbers() {
    assert_eq!(to_integer("limit", 5.0), Ok(5));
    assert_eq!(to_integer("limit", -1.0), Ok(-1));
    assert_eq!(
        to_integer("limit", 9_007_199_254_740_991.0),
        Ok(9_007_199_254_740_991)
    );
}

#[test]
fn to_integer_rejects_non_integers_with_js_style_values() {
    assert_eq!(
        to_integer("depth", 10.9),
        Err("depth must be an integer, got 10.9".to_string())
    );
    assert_eq!(
        to_integer("line", f64::NAN),
        Err("line must be an integer, got NaN".to_string())
    );
    assert_eq!(
        to_integer("depth", f64::INFINITY),
        Err("depth must be an integer, got Infinity".to_string())
    );
    assert_eq!(
        to_integer("limit", f64::NEG_INFINITY),
        Err("limit must be an integer, got -Infinity".to_string())
    );
    assert_eq!(
        to_integer("limit", 1e20),
        Err("limit must be at most 9007199254740991, got 100000000000000000000".to_string())
    );
    assert_eq!(
        to_integer("limit", -1e20),
        Err("limit must be at least -9007199254740991, got -100000000000000000000".to_string())
    );
}
