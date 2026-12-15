//! Misc utilities. Port of semble `utils.py`.

use indexmap::IndexMap;
use serde_json::{json, Value};

use crate::chunking::core::split_lines_keep_ends;
use crate::search::SearchResult;
use crate::types::Chunk;

/// Map a CLI/MCP `max_snippet_lines` wire value (`--max-snippet-lines`, or the
/// tool's `max_snippet_lines` argument) to the `Option<usize>` cap that
/// [`format_results`] takes. Absent (`None`) → full chunk content; a negative
/// value clamps to `0` (no code); a value above `usize::MAX` (32-bit targets)
/// saturates instead of wrapping.
pub fn resolve_snippet_lines(value: Option<i64>) -> Option<usize> {
    value.map(|n| usize::try_from(n.max(0)).unwrap_or(usize::MAX))
}

/// Serialize a search result to the flat CLI/MCP wire dict — **snake_case**
/// fields (`file_path`, `start_line`, `end_line`, `score`, optional `content`),
/// matching semble `utils.format_results` after semble#198, plus csp's
/// optional `covering_test` (`{file_path, start_line, end_line}`), omitted when
/// no test reaches the result.
///
/// `max_snippet_lines` caps the `content` field so agents can spend fewer tokens
/// confirming a location before navigating to the file:
/// - `None` → full chunk content
/// - `Some(0)` → omit `content` entirely (path + line range only)
/// - `Some(n)` → the first `n` lines of content
pub fn result_to_dict(result: &SearchResult, max_snippet_lines: Option<usize>) -> Value {
    let c = &result.chunk;
    let mut entry = json!({
        "file_path": c.file_path,
        "start_line": c.start_line,
        "end_line": c.end_line,
        "score": result.score,
    });
    // A location-only result (#133) omits `content` exactly like `Some(0)`.
    let cap = if result.shape.location_only {
        Some(0)
    } else {
        max_snippet_lines
    };
    if let Some(content) = capped_content(&c.content, cap) {
        entry["content"] = json!(content);
    }
    // csp addition (#132): present only when a test reaches the result.
    if let Some(test) = &result.covering_test {
        entry["covering_test"] = json!({
            "file_path": test.file_path,
            "start_line": test.start_line,
            "end_line": test.end_line,
        });
    }
    // csp additions (#133): present only when requested / produced.
    if let Some(signals) = &result.shape.signals {
        entry["signals"] = json!(signals.iter().map(|s| s.name()).collect::<Vec<_>>());
    }
    if !result.shape.merged_from.is_empty() {
        entry["merged_from"] = json!(result
            .shape
            .merged_from
            .iter()
            .map(|r| json!({ "start_line": r.start_line, "end_line": r.end_line }))
            .collect::<Vec<_>>());
    }
    entry
}

/// The `content` the wire carries under `max_snippet_lines`: `None` when the
/// cap omits it (`Some(0)`), the whole content for `None`, else its first `n`
/// lines. The one place the cap is applied, shared by the formatter and the
/// snippet budget so both see the same bytes.
pub fn capped_content(content: &str, max_snippet_lines: Option<usize>) -> Option<String> {
    match max_snippet_lines {
        None => Some(content.to_string()),
        Some(0) => None,
        Some(n) => {
            // Python `splitlines()` also breaks on bare `\r`; `str::lines()`
            // does not, so reuse the chunker's splitter for line parity.
            let snippet: Vec<&str> = split_lines_keep_ends(content)
                .into_iter()
                .take(n)
                .map(|l| l.trim_end_matches(['\r', '\n']))
                .collect();
            Some(snippet.join("\n"))
        }
    }
}

/// Build the `{ query, results }` payload the CLI prints and the MCP server
/// returns. Port of `utils.format_results`. `max_snippet_lines` is forwarded to
/// [`result_to_dict`] to cap each result's `content`.
///
/// `repos` is a merged index's [`sources`](crate::indexing::index::CspIndex::sources)
/// (label → source). When non-empty it is emitted as a top-level `"repos"` key
/// so callers can map each `"{label}/…"` file path back to its repo; a
/// single-source index passes an empty map and the payload has no such key.
pub fn format_results(
    query: &str,
    results: &[SearchResult],
    max_snippet_lines: Option<usize>,
    repos: &IndexMap<String, String>,
) -> Value {
    let mut out = json!({
        "query": query,
        "results": results
            .iter()
            .map(|r| result_to_dict(r, max_snippet_lines))
            .collect::<Vec<_>>(),
    });
    if let Some(repos) = repos_value(repos) {
        out["repos"] = repos;
    }
    out
}

/// A merged index's `repos` value (label → source, in merge order), or `None`
/// for a single-source index. Shared by `search` output and the graph tools.
pub fn repos_value(repos: &IndexMap<String, String>) -> Option<Value> {
    if repos.is_empty() {
        return None;
    }
    // Built entry by entry: csp's indexmap has no serde feature.
    Some(Value::Object(
        repos
            .iter()
            .map(|(label, source)| (label.clone(), json!(source)))
            .collect(),
    ))
}

const GIT_URL_SCHEMES: [&str; 6] = [
    "https://",
    "http://",
    "ssh://",
    "git://",
    "git+ssh://",
    "file://",
];

/// Return true if `path` looks like a remote git URL rather than a local path.
pub fn is_git_url(path: &str) -> bool {
    if GIT_URL_SCHEMES
        .iter()
        .any(|scheme| path.starts_with(scheme))
    {
        return true;
    }
    is_scp_git_url(path)
}

/// Reproduce `/^[\w.-]+@[\w.-]+:(?!\/)/`: a scp-style git URL such as
/// `user@host:repo`, but not `user@host:/abs/path`. The negative lookahead is
/// implemented directly (the Rust `regex` crate does not support lookarounds).
fn is_scp_git_url(path: &str) -> bool {
    let b = path.as_bytes();
    let n = b.len();
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'-';

    let mut i = 0;
    // [\w.-]+
    while i < n && is_word(b[i]) {
        i += 1;
    }
    if i == 0 {
        return false;
    }
    // @
    if i >= n || b[i] != b'@' {
        return false;
    }
    i += 1;
    // [\w.-]+
    let host_start = i;
    while i < n && is_word(b[i]) {
        i += 1;
    }
    if i == host_start {
        return false;
    }
    // :
    if i >= n || b[i] != b':' {
        return false;
    }
    i += 1;
    // (?!\/) — the char after ':' must not be a slash (end-of-string is fine).
    !(i < n && b[i] == b'/')
}

/// Return the chunk containing `line` in `file_path`, or `None`.
///
/// A strict inner match (`line < end_line`) wins immediately; a boundary match
/// (`line == end_line`) is kept only as a fallback so end-of-file lines still
/// resolve. Path separators (`\\` and `/`) are treated as equal on both sides,
/// since chunk paths are stored with the platform-native separator and callers
/// may pass either form (upstream semble #244). Mirrors `semble.utils.resolve_chunk`.
pub fn resolve_chunk<'a>(chunks: &'a [Chunk], file_path: &str, line: u32) -> Option<&'a Chunk> {
    let mut fallback: Option<&Chunk> = None;
    for chunk in chunks {
        if paths_eq_normalized(&chunk.file_path, file_path)
            && chunk.start_line <= line
            && line <= chunk.end_line
        {
            if line < chunk.end_line {
                return Some(chunk);
            }
            if fallback.is_none() {
                fallback = Some(chunk);
            }
        }
    }
    fallback
}

/// Render a graph query answer as pretty JSON, the text the CLI prints and
/// the MCP tools return.
pub fn render_graph<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|e| e.to_string())
}

/// Compare two paths treating `\\` and `/` as the same separator, without
/// allocating. Equivalent to upstream's `a.replace("\\", "/") == b.replace("\\", "/")`.
fn paths_eq_normalized(a: &str, b: &str) -> bool {
    fn is_sep(c: u8) -> bool {
        c == b'/' || c == b'\\'
    }
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .all(|(x, y)| x == y || (is_sep(x) && is_sep(y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_to_dict_cap_splits_crlf_and_bare_cr_like_python_splitlines() {
        let r = result("a\r\nb\rc\nd");
        let d = result_to_dict(&r, Some(3));
        assert_eq!(d["content"], json!("a\nb\nc"));
    }

    #[test]
    fn resolve_snippet_lines_maps_wire_value_to_cap() {
        assert!(resolve_snippet_lines(None).is_none());
        assert_eq!(resolve_snippet_lines(Some(3)), Some(3));
        assert_eq!(resolve_snippet_lines(Some(0)), Some(0));
        assert_eq!(resolve_snippet_lines(Some(-4)), Some(0));
    }

    fn chunk(file_path: &str, start_line: u32, end_line: u32) -> Chunk {
        Chunk {
            content: String::new(),
            file_path: file_path.to_string(),
            start_line,
            end_line,
            language: None,
            definitions: None,
        }
    }

    fn result(content: &str) -> SearchResult {
        SearchResult::new(
            Chunk {
                content: content.to_string(),
                file_path: "a.ts".to_string(),
                start_line: 1,
                end_line: 3,
                language: Some("ts".to_string()),
                definitions: None,
            },
            0.5,
            None,
        )
    }

    #[test]
    fn format_results_flat_shape_with_full_content() {
        let out = format_results(
            "q",
            &[result("line1\nline2\nline3")],
            None,
            &IndexMap::new(),
        );
        let entry = &out["results"][0];
        // Flat shape: fields live at the top level, no nested `chunk`.
        assert!(entry.get("chunk").is_none());
        assert_eq!(entry["file_path"], "a.ts");
        assert_eq!(entry["start_line"], 1);
        assert_eq!(entry["end_line"], 3);
        assert_eq!(entry["score"], 0.5);
        assert_eq!(entry["content"], "line1\nline2\nline3");
        assert_eq!(out["query"], "q");
        // A single-source index carries no `repos` key.
        assert!(out.get("repos").is_none());
    }

    #[test]
    fn result_to_dict_appends_the_covering_test_after_content() {
        let mut covered = result("x");
        covered.covering_test = Some(crate::graph::CoveringTest {
            file_path: "tests/a_test.ts".to_string(),
            start_line: 4,
            end_line: 9,
        });
        for cap in [None, Some(0)] {
            let entry = result_to_dict(&covered, cap);
            let content = if cap.is_none() {
                r#","content":"x""#
            } else {
                ""
            };
            assert_eq!(
                entry.to_string(),
                format!(
                    r#"{{"file_path":"a.ts","start_line":1,"end_line":3,"score":0.5{content},"covering_test":{{"file_path":"tests/a_test.ts","start_line":4,"end_line":9}}}}"#
                )
            );
        }
    }

    #[test]
    fn format_results_adds_repos_for_a_merged_index() {
        let repos = IndexMap::from([
            ("zeta".to_string(), "/a/zeta".to_string()),
            (
                "alpha".to_string(),
                "https://github.com/org/alpha".to_string(),
            ),
        ]);
        let out = format_results("q", &[result("x")], None, &repos);
        assert_eq!(
            out["repos"],
            json!({ "zeta": "/a/zeta", "alpha": "https://github.com/org/alpha" })
        );
        assert_eq!(out["results"][0]["file_path"], "a.ts");
    }

    /// Serialized key order follows upstream `format_results`: top-level
    /// `query`, `results`, `repos`; per result `file_path`, `start_line`,
    /// `end_line`, `score`, `content`; `repos` in merge order, not by label.
    #[test]
    fn format_results_serializes_keys_in_upstream_order() {
        let repos = IndexMap::from([
            ("zeta".to_string(), "/a/zeta".to_string()),
            ("alpha".to_string(), "/b/alpha".to_string()),
        ]);
        let out = format_results("q", &[result("x")], None, &repos);
        assert_eq!(
            out.to_string(),
            r#"{"query":"q","results":[{"file_path":"a.ts","start_line":1,"end_line":3,"score":0.5,"content":"x"}],"repos":{"zeta":"/a/zeta","alpha":"/b/alpha"}}"#
        );
    }

    #[test]
    fn result_to_dict_truncates_to_n_lines() {
        let entry = result_to_dict(&result("line1\nline2\nline3\nline4"), Some(2));
        assert_eq!(entry["content"], "line1\nline2");
    }

    #[test]
    fn result_to_dict_omits_content_when_zero() {
        let entry = result_to_dict(&result("line1\nline2"), Some(0));
        assert!(entry.get("content").is_none());
        // Location metadata is still present so the agent can navigate.
        assert_eq!(entry["file_path"], "a.ts");
        assert_eq!(entry["start_line"], 1);
        assert_eq!(entry["end_line"], 3);
    }

    #[test]
    fn result_to_dict_more_lines_than_content_returns_all() {
        let entry = result_to_dict(&result("only\ntwo"), Some(10));
        assert_eq!(entry["content"], "only\ntwo");
    }

    #[test]
    fn recognises_scheme_git_urls() {
        for url in [
            "https://github.com/owner/repo.git",
            "http://example.com/repo",
            "ssh://git@host/repo",
            "git://host/repo",
            "git+ssh://git@host/repo",
            "file:///tmp/repo",
        ] {
            assert!(is_git_url(url), "{url} should be a git url");
        }
    }

    #[test]
    fn recognises_scp_style_git_urls() {
        assert!(is_git_url("git@github.com:owner/repo.git"));
        assert!(is_git_url("user@host:repo"));
    }

    #[test]
    fn rejects_local_paths() {
        assert!(!is_git_url("/abs/path/to/repo"));
        assert!(!is_git_url("./relative/repo"));
        assert!(!is_git_url("repo"));
        // scp form but with an absolute path after `:` is NOT a git url.
        assert!(!is_git_url("user@host:/abs/path"));
    }

    #[test]
    fn resolve_chunk_inner_match_wins() {
        let chunks = [chunk("a.ts", 1, 10), chunk("a.ts", 5, 20)];
        // line 5 is strictly inside the first chunk (5 < 10) → first wins.
        assert_eq!(resolve_chunk(&chunks, "a.ts", 5), Some(&chunks[0]));
    }

    #[test]
    fn resolve_chunk_boundary_is_fallback() {
        let chunks = [chunk("a.ts", 1, 5), chunk("a.ts", 5, 20)];
        // line 5 == end_line of the first (boundary) but strictly inside the
        // second (5 < 20) → the strict inner match wins over the boundary.
        assert_eq!(resolve_chunk(&chunks, "a.ts", 5), Some(&chunks[1]));
    }

    #[test]
    fn resolve_chunk_returns_boundary_when_only_match() {
        let chunks = [chunk("a.ts", 1, 5)];
        assert_eq!(resolve_chunk(&chunks, "a.ts", 5), Some(&chunks[0]));
    }

    #[test]
    fn resolve_chunk_none_when_no_match() {
        let chunks = [chunk("a.ts", 1, 5)];
        assert_eq!(resolve_chunk(&chunks, "b.ts", 3), None);
        assert_eq!(resolve_chunk(&chunks, "a.ts", 99), None);
    }

    #[test]
    fn resolve_chunk_backslash_input_matches_forward_slash_chunk() {
        // Windows-style input against a chunk stored with `/` (semble #244).
        let chunks = [chunk("src/lib/a.ts", 1, 10)];
        assert_eq!(
            resolve_chunk(&chunks, "src\\lib\\a.ts", 5),
            Some(&chunks[0])
        );
    }

    #[test]
    fn resolve_chunk_forward_slash_input_matches_backslash_chunk() {
        // Forward-slash input (e.g. copied from docs) against a chunk stored
        // with the Windows-native `\` separator; boundary fallback still applies.
        let chunks = [chunk("src\\lib\\a.ts", 1, 5)];
        assert_eq!(resolve_chunk(&chunks, "src/lib/a.ts", 3), Some(&chunks[0]));
        assert_eq!(resolve_chunk(&chunks, "src/lib/a.ts", 5), Some(&chunks[0]));
        assert_eq!(resolve_chunk(&chunks, "src/lib/b.ts", 3), None);
    }

    #[test]
    fn output_is_unchanged_by_extracted_definitions() {
        // Definitions live only in the index (#131); CLI/MCP output and the
        // `ChunkDict` the SDK mirrors stay byte-identical.
        let plain = result("def foo():\n    pass\n");
        let mut with_defs = plain.clone();
        with_defs.chunk.definitions = Some(vec![crate::types::Definition {
            name: "foo".into(),
            kind: "function".into(),
            line: 1,
        }]);
        let repos = IndexMap::new();
        assert_eq!(
            format_results("foo", std::slice::from_ref(&with_defs), None, &repos).to_string(),
            format_results("foo", std::slice::from_ref(&plain), None, &repos).to_string()
        );
        assert_eq!(
            crate::types::chunk_to_dict(&with_defs.chunk),
            crate::types::chunk_to_dict(&plain.chunk)
        );
    }

    #[test]
    fn capped_content_matches_the_wire_and_omits_on_zero() {
        let text = "a\r\nb\nc\n";
        assert_eq!(capped_content(text, None).as_deref(), Some(text));
        assert_eq!(capped_content(text, Some(0)), None);
        assert_eq!(capped_content(text, Some(2)).as_deref(), Some("a\nb"));
        let wire = result_to_dict(&result(text), Some(2));
        assert_eq!(wire["content"], "a\nb");
    }

    #[test]
    fn shaping_keys_appear_only_when_set_and_in_order() {
        let plain = result("x\ny\n");
        let dict = result_to_dict(&plain, None);
        assert!(dict.get("signals").is_none() && dict.get("merged_from").is_none());

        let mut shaped = result("x\ny\n");
        shaped.shape.signals = Some(vec![crate::ranking::signals::Signal::Definition]);
        shaped.shape.merged_from = vec![crate::search::LineRange {
            start_line: 1,
            end_line: 2,
        }];
        shaped.covering_test = Some(crate::graph::CoveringTest {
            file_path: "t.ts".into(),
            start_line: 1,
            end_line: 2,
        });
        let text = result_to_dict(&shaped, None).to_string();
        let pos = |k: &str| text.find(&format!("\"{k}\"")).unwrap();
        assert!(pos("content") < pos("covering_test"));
        assert!(pos("covering_test") < pos("signals"));
        assert!(pos("signals") < pos("merged_from"));
        assert!(text.contains(r#""signals":["definition"]"#));
        assert!(text.contains(r#""merged_from":[{"start_line":1,"end_line":2}]"#));

        // Requested but none fired: present and empty.
        let mut empty = result("x");
        empty.shape.signals = Some(vec![]);
        assert_eq!(
            result_to_dict(&empty, None)["signals"],
            serde_json::json!([])
        );
    }

    #[test]
    fn a_location_only_result_omits_content_like_a_zero_cap() {
        let mut r = result("code\n");
        r.shape.location_only = true;
        let dict = result_to_dict(&r, None);
        assert!(dict.get("content").is_none());
        assert_eq!(dict, result_to_dict(&result("code\n"), Some(0)));
    }
}
