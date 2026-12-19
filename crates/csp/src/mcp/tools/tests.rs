use super::*;
use crate::indexing::dense::make_stub_model;
use crate::indexing::dense::SelectableBasicBackend;
use crate::indexing::index::{CspIndex, CspIndexState};
use crate::indexing::lexical::LexicalIndex;
use crate::indexing::sparse::Bm25Index;
use crate::mcp::test_support::{Stub, CODE};
use crate::types::Chunk;
use serde_json::json;

fn index_with_chunk() -> CspIndex {
    let chunk = Chunk {
        content: "fn main() {}".to_string(),
        file_path: "a.ts".to_string(),
        start_line: 1,
        end_line: 10,
        language: Some("typescript".to_string()),
        definitions: None,
    };
    CspIndex::new(CspIndexState {
        model: make_stub_model(4),
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[vec!["main".to_string()]])),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vec![vec![1.0, 0.0, 0.0, 0.0]])
            .unwrap(),
        chunks: vec![chunk],
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph: Default::default(),
    })
}

#[test]
fn search_tool_no_results() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let out = search_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "anything",
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    assert_eq!(out, json!({ "error": "No results found." }).to_string());
}

struct OneChunkSeam;
impl LoadOrBuild for OneChunkSeam {
    fn load_or_build(
        &self,
        _s: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        Ok(index_with_chunk())
    }

    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        None
    }
}

#[test]
fn search_tool_returns_results_json() {
    let mut cache = IndexCache::with_seam(OneChunkSeam);
    let out = search_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "main",
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(value.get("query").is_some());
    assert!(value["results"].as_array().is_some());
    // Full content by default (max_snippet_lines = None).
    assert!(value["results"][0].get("content").is_some());
}

#[test]
fn search_tool_records_savings_when_stats_file_given() {
    let mut cache = IndexCache::with_seam(OneChunkSeam);
    let dir = tempfile::tempdir().unwrap();
    let stats_file = dir.path().join("savings.jsonl");
    let _ = search_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "main",
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        Some(&stats_file),
    );
    let content = std::fs::read_to_string(&stats_file).unwrap();
    let lines: Vec<&str> = content.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("\"call\":\"search\""));
}

#[test]
fn search_tool_respects_max_snippet_lines_zero() {
    let mut cache = IndexCache::with_seam(OneChunkSeam);
    let out = search_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "main",
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        Some(0),
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    let entry = &value["results"][0];
    // 0 lines → no content, but the location metadata is still present.
    assert!(entry.get("content").is_none());
    assert_eq!(entry["file_path"], "a.ts");
}

#[test]
fn find_related_no_chunk_message() {
    let mut cache = IndexCache::with_seam(OneChunkSeam);
    let out = find_related_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "nope.ts",
        1,
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    assert!(out.contains("No chunk found at nope.ts:1"));
}

#[test]
fn find_related_returns_json_for_known_chunk() {
    let mut cache = IndexCache::with_seam(OneChunkSeam);
    let out = find_related_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "a.ts",
        5,
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    // Either related results or the no-related error — both valid JSON.
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(value.get("query").is_some() || value.get("error").is_some());
}

/// `a.py` defines `helper`; `tests/test_a.py`'s `test_helper` calls it.
fn index_with_covered_chunk() -> CspIndex {
    use crate::graph::{CallSite, FileGraph, GraphSymbol};
    use crate::types::Definition;
    let symbol = |name: &str, start: u32, end: u32| GraphSymbol {
        name: name.into(),
        kind: "function".into(),
        line: start,
        start_line: start,
        end_line: end,
        parent: None,
        owner: None,
        declaration: false,
        signature: None,
    };
    let chunk = |path: &str, name: &str, start: u32, end: u32, content: &str| Chunk {
        content: content.to_string(),
        file_path: path.to_string(),
        start_line: start,
        end_line: end,
        language: Some("python".to_string()),
        definitions: Some(vec![Definition {
            name: name.into(),
            kind: "function".into(),
            line: start,
        }]),
    };
    let graph = [
        (
            "a.py".to_string(),
            FileGraph {
                symbols: vec![symbol("helper", 1, 2)],
                ..FileGraph::default()
            },
        ),
        (
            "tests/test_a.py".to_string(),
            FileGraph {
                test: true,
                symbols: vec![symbol("test_helper", 3, 4)],
                calls: vec![CallSite {
                    name: "helper".into(),
                    line: 4,
                    caller: Some(0),
                    qualifier: None,
                    qualified_only: false,
                }],
                ..FileGraph::default()
            },
        ),
    ]
    .into();
    CspIndex::new(CspIndexState {
        model: make_stub_model(4),
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[
            vec!["helper".to_string()],
            vec!["test_helper".to_string(), "helper".to_string()],
        ])),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vec![
            vec![1.0, 0.0, 0.0, 0.0],
            vec![0.0, 1.0, 0.0, 0.0],
        ])
        .unwrap(),
        chunks: vec![
            chunk("a.py", "helper", 1, 2, "def helper():\n    return 1\n"),
            chunk(
                "tests/test_a.py",
                "test_helper",
                3,
                4,
                "def test_helper():\n    helper()\n",
            ),
        ],
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph,
    })
}

struct CoveredSeam;
impl LoadOrBuild for CoveredSeam {
    fn load_or_build(
        &self,
        _s: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        Ok(index_with_covered_chunk())
    }

    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        None
    }
}

#[test]
fn search_tool_reports_the_covering_test_only_where_one_reaches() {
    // AC-008/AC-009 through the MCP `search` tool.
    let mut cache = IndexCache::with_seam(CoveredSeam);
    let out = search_tool(
        &mut cache,
        Some("/tmp/repo"),
        None,
        "helper",
        None,
        CODE,
        5,
        &ShapeOptions::default(),
        Some(0),
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    let results = value["results"].as_array().unwrap();
    let by_path = |path: &str| {
        results
            .iter()
            .find(|r| r["file_path"] == path)
            .unwrap_or_else(|| panic!("{path} missing from {out}"))
    };
    assert_eq!(
        by_path("a.py")["covering_test"],
        json!({ "file_path": "tests/test_a.py", "start_line": 3, "end_line": 4 })
    );
    assert!(by_path("tests/test_a.py").get("covering_test").is_none());
}
