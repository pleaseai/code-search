//! `search` / `find-related` subcommand bodies: index loading (explicit
//! `--index` or the on-disk auto-cache) and the JSON output for each call.

use std::path::Path;

use csp::indexing::index::{load_or_build_index, CspIndex, LoadOrBuildOptions, QueryOptions};
use csp::stats::save_search_stats;
use csp::types::{CallType, ContentType};
use csp::utils::{format_results, resolve_chunk};

/// Load the index for a search/find-related call: explicit `--index` loads
/// verbatim; otherwise route through the on-disk auto-cache.
pub(crate) fn load_index(
    index_path: Option<&str>,
    source: &str,
    content: Vec<ContentType>,
    git_ref: Option<String>,
) -> Result<CspIndex, String> {
    if let Some(path) = index_path {
        CspIndex::load_from_disk(Path::new(path))
    } else {
        load_or_build_index(
            source,
            &LoadOrBuildOptions {
                content: Some(content),
                git_ref,
                ..Default::default()
            },
        )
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
        format_results(query, &results, max_snippet_lines)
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
        &chunk.clone(),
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
        )
    };
    Ok(out.to_string())
}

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
        // The source tree is still on disk, so sizes are read lazily per result.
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
        // A nonzero value, not just the key: a lazy lookup that resolved nothing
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
