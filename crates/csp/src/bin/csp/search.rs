//! `search` / `find-related` subcommand bodies: index loading (explicit
//! `--index` or the on-disk auto-cache) and the JSON output for each call.

use std::path::Path;

use csp::indexing::index::{load_or_build_index, CspIndex, LoadOrBuildOptions, QueryOptions};
use csp::indexing::source::dedup_sources;
use csp::stats::save_search_stats;
use csp::types::{CallType, ContentType};
use csp::utils::{format_results, resolve_chunk};

/// Load the index for a search/find-related call over `paths` (empty → the
/// current directory): explicit `--index` loads verbatim; otherwise each path
/// routes through the on-disk auto-cache (so each part is cached under its own
/// key, as upstream saves each part) and several are merged into one index.
/// Spellings of one repo are de-duplicated first (csp-only; upstream lets
/// `merge` reject them as the same repo twice).
/// The merged index itself is never saved. `--index` and `--ref` are
/// single-source, so either one with several paths is an error.
pub(crate) fn load_index(
    index_path: Option<&str>,
    paths: &[String],
    content: Vec<ContentType>,
    git_ref: Option<String>,
) -> Result<CspIndex, String> {
    load_index_with(
        index_path,
        paths,
        LoadOrBuildOptions {
            content: Some(content),
            git_ref,
            ..Default::default()
        },
    )
}

/// [`load_index`] with the auto-cache options injected, so tests can keep
/// their builds out of the real `~/.csp`.
fn load_index_with(
    index_path: Option<&str>,
    paths: &[String],
    options: LoadOrBuildOptions,
) -> Result<CspIndex, String> {
    // Two spellings of one repo (`r` and `r/`, a URL with and without `.git`)
    // are searched once, under the first spelling given.
    let paths = dedup_sources(paths);
    if paths.len() > 1 {
        if index_path.is_some() {
            return Err(
                "--index loads one saved index and can't be combined with several \
                 paths. Pass a single path, or drop --index."
                    .to_string(),
            );
        }
        if options.git_ref.is_some() {
            return Err(
                "--ref pins a single git URL and can't be combined with several \
                 paths. Search one repo with --ref, or drop it."
                    .to_string(),
            );
        }
    }
    if let Some(path) = index_path {
        return CspIndex::load_from_disk(Path::new(path));
    }
    match paths.as_slice() {
        [] => load_or_build_index(".", &options),
        [path] => load_or_build_index(path, &options),
        _ => CspIndex::merge(
            paths
                .iter()
                .map(|path| {
                    load_or_build_index(path, &options).map(|index| (path.to_string(), index))
                })
                .collect::<Result<Vec<_>, String>>()?,
        ),
    }
}

/// JSON output for `search`. `stats_file` records token-savings telemetry when
/// `Some`; tests pass `None` to stay off the real `~/.csp` file.
pub(crate) fn search_output(
    index: &CspIndex,
    query: &str,
    top_k: usize,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> String {
    let results = index.search(
        query,
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
    );
    if let Some(stats_file) = stats_file {
        save_search_stats(
            stats_file,
            &results,
            CallType::Search,
            &index.file_sizes,
            max_snippet_lines,
        );
    }
    let out = if results.is_empty() {
        serde_json::json!({ "error": "No results found." })
    } else {
        format_results(query, &results, max_snippet_lines, &index.sources)
    };
    out.to_string()
}

/// JSON output for `find-related`, or an error message string.
pub(crate) fn find_related_output(
    index: &CspIndex,
    file: &str,
    line: &str,
    top_k: usize,
    max_snippet_lines: Option<usize>,
    stats_file: Option<&Path>,
) -> Result<String, String> {
    let Ok(line_num) = line.parse::<i64>() else {
        return Err(format!("line must be an integer, got: {line}"));
    };
    // Guard the full u32 range, not just the lower bound — a line number above
    // u32::MAX would otherwise wrap on `as u32` and resolve the wrong chunk.
    let chunk = if (0..=i64::from(u32::MAX)).contains(&line_num) {
        resolve_chunk(&index.chunks, file, line_num as u32)
    } else {
        None
    };
    let Some(chunk) = chunk else {
        return Err(format!("No chunk found at {file}:{line_num}."));
    };
    let related = index.find_related(
        chunk,
        &QueryOptions {
            top_k: Some(top_k),
            ..Default::default()
        },
    );
    if let Some(stats_file) = stats_file {
        save_search_stats(
            stats_file,
            &related,
            CallType::FindRelated,
            &index.file_sizes,
            max_snippet_lines,
        );
    }
    let out = if related.is_empty() {
        serde_json::json!({ "error": format!("No related chunks found for {file}:{line_num}.") })
    } else {
        format_results(
            &format!("Chunks related to {file}:{line_num}"),
            &related,
            max_snippet_lines,
            &index.sources,
        )
    };
    Ok(out.to_string())
}

#[cfg(test)]
#[path = "search_golden_tests.rs"]
mod golden_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::build_index_dir;
    use csp::indexing::index::LoadOptions;
    use tempfile::tempdir;

    #[test]
    fn search_output_shapes_results() {
        let dir = build_index_dir();
        let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
        let out = search_output(&idx, "greet", 5, None, None);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(value.get("results").is_some() || value.get("error").is_some());
        if let Some(results) = value.get("results").and_then(|r| r.as_array()) {
            if let Some(first) = results.first() {
                // Flat wire shape (semble#198): fields at the top level.
                assert!(first.get("chunk").is_none());
                assert!(first.get("file_path").is_some());
                assert!(first.get("start_line").is_some());
                // CLI default (None) keeps the full content.
                assert!(first.get("content").is_some());
            }
        }
        // A single-source index has no `repos` key.
        assert!(value.get("repos").is_none());
    }

    /// `<root>/api/api.ts` and `<root>/web/web.ts`, plus a cache home under
    /// `<root>/home` so the builds never touch the real `~/.csp`.
    fn two_repos() -> (tempfile::TempDir, Vec<String>, LoadOrBuildOptions) {
        let root = tempdir().unwrap();
        let mut paths = Vec::new();
        for name in ["web", "api"] {
            let dir = root.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(
                dir.join(format!("{name}.ts")),
                format!("export function greet_{name}(name: string) {{ return `hi ${{name}}` }}\n"),
            )
            .unwrap();
            paths.push(dir.to_string_lossy().into_owned());
        }
        let options = LoadOrBuildOptions {
            base_dir: Some(root.path().join("home")),
            content: Some(vec![ContentType::Code]),
            ..Default::default()
        };
        (root, paths, options)
    }

    #[test]
    fn several_paths_search_as_one_merged_index() {
        let (root, paths, options) = two_repos();
        let idx = load_index_with(None, &paths, options).unwrap();
        let stats_file = root.path().join("savings.jsonl");
        let out = search_output(&idx, "greet", 5, None, Some(&stats_file));
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();

        let mut files: Vec<&str> = value["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["file_path"].as_str().unwrap())
            .collect();
        files.sort_unstable();
        assert_eq!(files, ["api/api.ts", "web/web.ts"]);
        let repos = value["repos"].as_object().unwrap();
        assert_eq!(repos.keys().collect::<Vec<_>>(), ["api", "web"]);
        assert!(repos["web"].as_str().unwrap().ends_with("web"));

        // Savings still resolve sizes through the `<label>/` prefix.
        let record: serde_json::Value =
            serde_json::from_str(std::fs::read_to_string(&stats_file).unwrap().trim()).unwrap();
        assert!(record["file_chars"].as_u64().unwrap() > 0);

        // Each part was cached under its own key; the merge was not saved.
        let cached = std::fs::read_dir(root.path().join("home/index")).unwrap();
        assert_eq!(cached.count(), 2);
    }

    /// Spellings of one repo are searched once, under the first spelling,
    /// instead of `merge` rejecting them as the same repo twice.
    /// `repos` follows the merge's order (by source path), not the labels'
    /// alphabetical order: `/a/zeta` comes before `/b/alpha`.
    #[test]
    fn merged_output_lists_repos_in_merge_order() {
        let (root, _, options) = two_repos();
        let mut paths = Vec::new();
        for (parent, name) in [("b", "alpha"), ("a", "zeta")] {
            let dir = root.path().join(parent).join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("m.ts"), "export function greet() {}\n").unwrap();
            paths.push(dir.to_string_lossy().into_owned());
        }
        let idx = load_index_with(None, &paths, options).unwrap();
        let out = search_output(&idx, "greet", 5, None, None);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        let repos = value["repos"].as_object().unwrap();
        assert_eq!(repos.keys().collect::<Vec<_>>(), ["zeta", "alpha"]);
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["query", "results", "repos"]);
    }

    #[test]
    fn several_spellings_of_one_path_search_as_one_repo() {
        let (root, paths, options) = two_repos();
        let web = &paths[0];
        let spellings = vec![format!("{web}/"), web.clone(), format!("{web}/../web")];
        let idx = load_index_with(None, &spellings, options.clone()).unwrap();
        assert!(idx.sources.is_empty(), "not a merged index");
        assert!(idx.chunks.iter().all(|c| c.file_path == "web.ts"));

        // With a second repo the list still merges, each repo once.
        let with_api = vec![web.clone(), paths[1].clone(), format!("{web}/")];
        let idx = load_index_with(None, &with_api, options).unwrap();
        assert_eq!(idx.sources.keys().collect::<Vec<_>>(), ["api", "web"]);
        let cached = std::fs::read_dir(root.path().join("home/index")).unwrap();
        assert_eq!(cached.count(), 2);
    }

    #[test]
    fn find_related_takes_a_prefixed_path_on_a_merged_index() {
        let (_root, paths, options) = two_repos();
        let idx = load_index_with(None, &paths, options).unwrap();
        let out = find_related_output(&idx, "web/web.ts", "1", 5, None, None).unwrap();
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(value["query"], "Chunks related to web/web.ts:1");
        assert_eq!(value["results"][0]["file_path"], "api/api.ts");
        assert!(value.get("repos").is_some());
    }

    #[test]
    fn index_and_ref_reject_several_paths() {
        let paths = vec!["a".to_string(), "b".to_string()];
        let err = load_index(Some("saved"), &paths, vec![], None).unwrap_err();
        assert!(err.starts_with("--index loads one saved index"), "{err}");
        let err = load_index(None, &paths, vec![], Some("main".to_string())).unwrap_err();
        assert!(err.starts_with("--ref pins a single git URL"), "{err}");
    }

    #[test]
    fn search_output_caps_snippet_lines() {
        let dir = build_index_dir();
        let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
        let out = search_output(&idx, "greet", 5, Some(0), None);
        let value: serde_json::Value = serde_json::from_str(&out).unwrap();
        if let Some(first) = value["results"].as_array().and_then(|r| r.first()) {
            assert!(first.get("content").is_none());
            assert!(first.get("file_path").is_some());
        }
    }

    #[test]
    fn search_output_records_savings_when_stats_file_given() {
        let dir = build_index_dir();
        let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
        // Sizes are recorded at build time, in the per-file manifest.
        // Look the size up under the path the chunks actually carry — that is
        // the key `save_search_stats` will use.
        let indexed_path = idx.chunks[0].file_path.clone();
        assert!(idx.file_sizes.get(&indexed_path).is_some());

        let stats = tempdir().unwrap();
        let stats_file = stats.path().join("savings.jsonl");
        let _ = search_output(&idx, "greet", 5, None, Some(&stats_file));

        let content = std::fs::read_to_string(&stats_file).unwrap();
        let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines.len(), 1);
        let record: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(record["call"], "search");
        // A nonzero value, not just the key: a size lookup that resolved nothing
        // would still serialize `"file_chars":0`.
        assert!(record["file_chars"].as_u64().unwrap() > 0);
        assert!(record["snippet_chars"].as_u64().unwrap() > 0);
    }

    #[test]
    fn find_related_rejects_non_integer_line() {
        let dir = build_index_dir();
        let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
        let err = find_related_output(&idx, "sample.ts", "abc", 5, None, None).unwrap_err();
        assert!(err.contains("line must be an integer"));
    }

    #[test]
    fn find_related_no_chunk_at_location() {
        let dir = build_index_dir();
        let idx = CspIndex::from_path(dir.path(), &LoadOptions::default()).unwrap();
        let err = find_related_output(&idx, "nope.ts", "1", 5, None, None).unwrap_err();
        assert!(err.contains("No chunk found"));
    }
}
