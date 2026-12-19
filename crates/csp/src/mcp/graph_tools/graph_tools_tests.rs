use std::path::Path;

use serde_json::Value;

use super::*;
use crate::graph::{CallSite, FileGraph, FileGraphs, GraphSymbol};
use crate::indexing::dense::{make_stub_model, SelectableBasicBackend};
use crate::indexing::index::{CspIndex, CspIndexState};
use crate::indexing::lexical::LexicalIndex;
use crate::indexing::sparse::Bm25Index;
use crate::types::Chunk;

const CODE: &[ContentType] = &[ContentType::Code];
const API: &str = "/tmp/csp-graph-tests/api";
const WEB: &str = "/tmp/csp-graph-tests/web";

fn sym(name: &str, start: u32, end: u32) -> GraphSymbol {
    GraphSymbol {
        name: name.into(),
        kind: "function".into(),
        line: start,
        start_line: start,
        end_line: end,
        parent: None,
        owner: None,
        declaration: false,
        signature: None,
    }
}

fn call(name: &str, line: u32, caller: Option<u32>) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
        qualifier: None,
        qualified_only: false,
    }
}

fn file(symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        symbols,
        calls,
        ..FileGraph::default()
    }
}

/// An index whose files each hold one chunk and the given graph facts.
fn index_of(graphs: FileGraphs) -> CspIndex {
    let chunks: Vec<Chunk> = graphs
        .keys()
        .map(|path| Chunk {
            content: format!("# {path}"),
            file_path: path.clone(),
            start_line: 1,
            end_line: 100,
            language: Some("python".into()),
            definitions: None,
        })
        .collect();
    let docs = vec![vec!["x".to_string()]; chunks.len()];
    CspIndex::new(CspIndexState {
        model: make_stub_model(4),
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&docs)),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vec![
            vec![1.0, 0.0, 0.0, 0.0];
            chunks.len()
        ])
        .unwrap(),
        chunks,
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph: graphs,
    })
}

/// `app.py::main` calls `parse` (in `lib.py`); `test_lib.py` tests `parse`.
fn lib_graphs() -> FileGraphs {
    let mut g = FileGraphs::new();
    g.insert(
        "app.py".into(),
        file(vec![sym("main", 1, 5)], vec![call("parse", 2, Some(0))]),
    );
    g.insert("lib.py".into(), file(vec![sym("parse", 1, 4)], vec![]));
    g.insert(
        "test_lib.py".into(),
        FileGraph {
            test: true,
            ..file(
                vec![sym("test_parse", 1, 3)],
                vec![call("parse", 2, Some(0))],
            )
        },
    );
    g
}

struct Fixed(FileGraphs);
impl LoadOrBuild for Fixed {
    fn load_or_build(
        &self,
        _s: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        Ok(index_of(self.0.clone()))
    }
    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        None
    }
}

/// Two repos, `api` and `web`; both define `handle`, and each calls its own.
struct TwoRepos;
impl LoadOrBuild for TwoRepos {
    fn load_or_build(
        &self,
        source: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        let repo = Path::new(source)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let mut g = FileGraphs::new();
        g.insert("svc.py".into(), file(vec![sym("handle", 1, 4)], vec![]));
        g.insert(
            format!("{repo}_entry.py"),
            file(vec![sym("entry", 1, 4)], vec![call("handle", 2, Some(0))]),
        );
        Ok(index_of(g))
    }
    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        Some(String::new())
    }
}

fn run<F: FnOnce(&mut IndexCache<Fixed>) -> String>(f: F) -> String {
    f(&mut IndexCache::with_seam(Fixed(lib_graphs())))
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|_| panic!("not json: {text}"))
}

#[test]
fn def_returns_the_rendered_locations() {
    let out = run(|c| def_tool(c, Some("/tmp/x"), None, "parse", None, CODE));
    let v = json(&out);
    assert_eq!(v["name"], "parse");
    assert_eq!(v["definitions"][0]["file_path"], "lib.py");
    assert!(out.contains('\n'), "pretty printed");
    let missing = json(&run(|c| {
        def_tool(c, Some("/tmp/x"), None, "nope", None, CODE)
    }));
    assert_eq!(missing["message"], "No definition found for `nope`.");
}

#[test]
fn neighbors_returns_callers_and_tests_apart() {
    let out = run(|c| {
        neighbors_tool(
            c,
            Some("/tmp/x"),
            None,
            Some("parse"),
            None,
            None,
            None,
            None,
            CODE,
        )
    });
    let g = &json(&out)["groups"][0];
    assert_eq!(g["callers"][0]["name"], "main");
    assert_eq!(
        g["callers"][0]["call_lines"],
        serde_json::json!([g["callers"][0]["call_line"]])
    );
    assert_eq!(g["tests"][0]["name"], "test_parse");
    let by_line = json(&run(|c| {
        neighbors_tool(
            c,
            Some("/tmp/x"),
            None,
            None,
            Some("lib.py"),
            Some(2),
            Some(1),
            None,
            CODE,
        )
    }));
    assert_eq!(by_line["groups"][0]["definition"]["name"], "parse");
    let zero = run(|c| {
        neighbors_tool(
            c,
            Some("/tmp/x"),
            None,
            Some("parse"),
            None,
            None,
            Some(0),
            None,
            CODE,
        )
    });
    assert_eq!(zero, "limit must be at least 1, got 0");
}

#[test]
fn impact_returns_the_walk_and_rejects_bad_options() {
    let out = run(|c| {
        impact_tool(
            c,
            Some("/tmp/x"),
            None,
            Some("parse"),
            None,
            None,
            &ImpactOptions::default(),
            None,
            CODE,
        )
    });
    let v = json(&out);
    assert_eq!(v["depth"], 3);
    assert_eq!(v["groups"][0]["callers"][0]["name"], "main");
    assert_eq!(
        v["groups"][0]["callers"][0]["call_lines"],
        serde_json::json!([v["groups"][0]["callers"][0]["call_line"]])
    );
    assert_eq!(v["groups"][0]["callers"][1]["test"], true);
    let bad = ImpactOptions {
        depth: Some(0),
        ..Default::default()
    };
    let out = run(|c| {
        impact_tool(
            c,
            Some("/tmp/x"),
            None,
            Some("parse"),
            None,
            None,
            &bad,
            None,
            CODE,
        )
    });
    assert_eq!(out, "depth must be between 1 and 10, got 0");
}

/// Fails the test if a tool loads or builds an index.
struct NeverLoads;
impl LoadOrBuild for NeverLoads {
    fn load_or_build(
        &self,
        source: &str,
        _c: &[ContentType],
        _r: Option<&str>,
    ) -> Result<CspIndex, String> {
        panic!("loaded {source} for a call with a bad option");
    }
    fn fingerprint(&self, _s: &str, _c: &[ContentType]) -> Option<String> {
        None
    }
}

#[test]
fn impact_rejects_a_bad_option_before_loading_an_index() {
    let cases = [
        (
            ImpactOptions {
                depth: Some(0),
                ..Default::default()
            },
            "depth must be between 1 and 10, got 0",
        ),
        (
            ImpactOptions {
                min_confidence: Some(1.5),
                ..Default::default()
            },
            "min_confidence must be between 0 and 1, got 1.5",
        ),
        (
            ImpactOptions {
                limit: Some(0),
                ..Default::default()
            },
            "limit must be at least 1, got 0",
        ),
    ];
    for (options, message) in cases {
        let mut cache = IndexCache::with_seam(NeverLoads);
        let out = impact_tool(
            &mut cache,
            Some("/tmp/x"),
            None,
            Some("parse"),
            None,
            None,
            &options,
            None,
            CODE,
        );
        assert_eq!(out, message);
    }
}

#[test]
fn neighbors_rejects_a_zero_limit_before_loading_an_index() {
    let mut cache = IndexCache::with_seam(NeverLoads);
    let out = neighbors_tool(
        &mut cache,
        Some("/tmp/x"),
        None,
        Some("parse"),
        None,
        None,
        Some(0),
        None,
        CODE,
    );
    assert_eq!(out, "limit must be at least 1, got 0");
}

#[test]
fn a_target_needs_a_name_or_a_file_and_line() {
    let msg = "Pass either name, or file_path and line.";
    assert!(graph_target(Some("a"), None, None).is_ok());
    assert!(graph_target(None, Some("a.py"), Some(3)).is_ok());
    for (n, f, l) in [
        (None, None, None),
        (Some("a"), Some("a.py"), Some(1)),
        (Some("a"), None, Some(1)),
        (None, Some("a.py"), None),
        (None, None, Some(1)),
    ] {
        assert_eq!(graph_target(n, f, l).unwrap_err(), msg);
    }
    let out = run(|c| neighbors_tool(c, Some("/tmp/x"), None, None, None, None, None, None, CODE));
    assert_eq!(out, msg);
    let out = run(|c| {
        impact_tool(
            c,
            Some("/tmp/x"),
            None,
            None,
            Some("a.py"),
            None,
            &ImpactOptions::default(),
            None,
            CODE,
        )
    });
    assert_eq!(out, msg);
}

#[test]
fn a_merged_selection_labels_locations_and_keeps_edges_inside_each_repo() {
    let mut cache = IndexCache::with_seam(TwoRepos);
    let repo = RepoSelection::Many(vec![WEB.to_string(), API.to_string()]);

    let def = json(&def_tool(
        &mut cache,
        None,
        None,
        "handle",
        Some(&repo),
        CODE,
    ));
    let paths: Vec<&str> = def["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["file_path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["api/svc.py", "web/svc.py"]);

    let n = json(&neighbors_tool(
        &mut cache,
        None,
        None,
        Some("handle"),
        None,
        None,
        None,
        Some(&repo),
        CODE,
    ));
    let groups = n["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    for (group, repo) in groups.iter().zip(["api", "web"]) {
        let callers = group["callers"].as_array().unwrap();
        assert_eq!(callers.len(), 1, "{repo}: no cross-repo edge");
        assert_eq!(callers[0]["file_path"], format!("{repo}/{repo}_entry.py"));
    }

    let i = json(&impact_tool(
        &mut cache,
        None,
        None,
        None,
        Some("web/svc.py"),
        Some(2),
        &ImpactOptions::default(),
        Some(&repo),
        CODE,
    ));
    let callers = i["groups"][0]["callers"].as_array().unwrap();
    assert_eq!(callers.len(), 1);
    assert_eq!(callers[0]["file_path"], "web/web_entry.py");
    assert_eq!(callers[0]["via"]["file_path"], "web/svc.py");
}

#[test]
fn merged_output_carries_repos_and_single_repo_output_does_not() {
    let mut cache = IndexCache::with_seam(TwoRepos);
    let repo = RepoSelection::Many(vec![WEB.to_string(), API.to_string()]);
    let def = json(&def_tool(
        &mut cache,
        None,
        None,
        "handle",
        Some(&repo),
        CODE,
    ));
    assert_eq!(def["repos"], serde_json::json!({ "api": API, "web": WEB }));
    let neighbors = json(&neighbors_tool(
        &mut cache,
        None,
        None,
        Some("handle"),
        None,
        None,
        None,
        Some(&repo),
        CODE,
    ));
    assert_eq!(neighbors["repos"], def["repos"]);
    let impact = json(&impact_tool(
        &mut cache,
        None,
        None,
        Some("handle"),
        None,
        None,
        &ImpactOptions::default(),
        Some(&repo),
        CODE,
    ));
    assert_eq!(impact["repos"], def["repos"]);

    let single = RepoSelection::from(API);
    for out in [
        def_tool(&mut cache, None, None, "handle", Some(&single), CODE),
        run(|c| def_tool(c, Some("/tmp/x"), None, "parse", None, CODE)),
    ] {
        assert!(json(&out).get("repos").is_none(), "{out}");
    }
}
