use super::*;
use crate::graph::{resolve, CallSite, FileGraph, FileGraphs, GraphSymbol};
use crate::types::Chunk;

pub(super) fn sym(name: &str, start: u32, end: u32) -> GraphSymbol {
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

pub(super) fn call(name: &str, line: u32, caller: Option<u32>) -> CallSite {
    CallSite {
        name: name.into(),
        line,
        caller,
        qualifier: None,
        qualified_only: false,
    }
}

pub(super) fn facts(
    symbols: Vec<GraphSymbol>,
    calls: Vec<CallSite>,
    imports: &[&str],
) -> FileGraph {
    FileGraph {
        symbols,
        calls,
        imports: imports.iter().map(|s| s.to_string()).collect(),
        ..FileGraph::default()
    }
}

pub(super) fn test_facts(symbols: Vec<GraphSymbol>, calls: Vec<CallSite>) -> FileGraph {
    FileGraph {
        test: true,
        ..facts(symbols, calls, &[])
    }
}

pub(super) fn build(entries: Vec<(&str, FileGraph)>, merged: bool) -> CallGraph {
    let graphs: FileGraphs = entries
        .into_iter()
        .map(|(p, g)| (p.to_string(), g))
        .collect();
    let chunks: Vec<Chunk> = graphs
        .keys()
        .map(|path| Chunk {
            content: String::new(),
            file_path: path.clone(),
            start_line: 1,
            end_line: 100,
            language: Some("python".into()),
            definitions: None,
        })
        .collect();
    resolve(&graphs, &chunks, merged)
}

pub(super) fn at(file: &str, line: i64) -> SymbolTarget {
    SymbolTarget::Location {
        file_path: file.into(),
        line,
    }
}

pub(super) fn name(n: &str) -> SymbolTarget {
    SymbolTarget::Name(n.into())
}

/// `a.py` imports `lib`; `lib.py` defines `parse` (called by `main` and a
/// file-level call in `a.py`, tested by `test_parse`) and calls `helper`.
fn sample() -> CallGraph {
    build(
        vec![
            (
                "a.py",
                facts(
                    vec![sym("main", 1, 10)],
                    vec![call("parse", 3, Some(0)), call("parse", 20, None)],
                    &["lib"],
                ),
            ),
            (
                "lib.py",
                facts(
                    vec![sym("parse", 1, 8), sym("helper", 10, 12)],
                    vec![call("helper", 4, Some(0))],
                    &[],
                ),
            ),
            (
                "tests/test_lib.py",
                test_facts(
                    vec![sym("test_parse", 1, 5)],
                    vec![call("parse", 2, Some(0))],
                ),
            ),
        ],
        false,
    )
}

#[test]
fn def_returns_every_definition_in_path_order() {
    let graph = build(
        vec![
            ("b.py", facts(vec![sym("get", 4, 6)], vec![], &[])),
            ("a.py", facts(vec![sym("get", 1, 3)], vec![], &[])),
        ],
        false,
    );
    let result = definitions(&graph, "get");
    let found: Vec<(&str, u32)> = result
        .definitions
        .iter()
        .map(|d| (d.file_path.as_str(), d.line))
        .collect();
    assert_eq!(found, vec![("a.py", 1), ("b.py", 4)]);
    assert_eq!(result.message, None);
}

#[test]
fn def_of_an_unknown_name_is_a_message_not_an_error() {
    let result = definitions(&sample(), "nope");
    assert!(result.definitions.is_empty());
    assert_eq!(
        result.message.as_deref(),
        Some("No definition found for `nope`.")
    );
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["definitions"], serde_json::json!([]));
}

#[test]
fn names_match_literally() {
    let graph = build(
        vec![(
            "a.py",
            facts(vec![sym("abc", 1, 2), sym("a.*", 3, 4)], vec![], &[]),
        )],
        false,
    );
    let found = definitions(&graph, "a.*");
    assert_eq!(found.definitions.len(), 1);
    assert_eq!(found.definitions[0].line, 3);
    assert!(definitions(&graph, "a*").definitions.is_empty());
    let n = neighbors(&graph, &name("a.*"), None).unwrap();
    assert_eq!(n.groups.len(), 1);
}

#[test]
fn neighbors_split_callers_callees_and_tests() {
    let graph = sample();
    let result = neighbors(&graph, &name("parse"), None).unwrap();
    assert_eq!(result.groups.len(), 1);
    let g = &result.groups[0];
    assert_eq!(g.definition.file_path, "lib.py");
    // The method caller, then the file-level caller with null name/kind.
    let callers: Vec<(Option<&str>, Option<&str>, u32, u32)> = g
        .callers
        .iter()
        .map(|c| (c.name.as_deref(), c.kind.as_deref(), c.line, c.call_line))
        .collect();
    assert_eq!(
        callers,
        vec![(Some("main"), Some("function"), 1, 3), (None, None, 20, 20)]
    );
    assert_eq!(g.callers[0].confidence, 1.0);
    assert_eq!(g.callers[1].start_line, 20);
    assert_eq!(g.callers[1].end_line, 20);
    assert_eq!(g.tests.len(), 1);
    assert_eq!(g.tests[0].name.as_deref(), Some("test_parse"));
    assert_eq!(g.tests[0].file_path, "tests/test_lib.py");
    assert_eq!(g.callees.len(), 1);
    assert_eq!(g.callees[0].name.as_deref(), Some("helper"));
    assert_eq!(g.imported_by, vec!["a.py".to_string()]);
    assert!(g.omitted.is_empty());

    let helper = neighbors(&graph, &name("helper"), None).unwrap();
    let h = &helper.groups[0];
    assert_eq!(h.callers[0].name.as_deref(), Some("parse"));
    assert_eq!(h.callers[0].call_line, 4);

    let main = neighbors(&graph, &name("main"), None).unwrap();
    let m = &main.groups[0];
    assert_eq!(m.callees.len(), 1);
    assert_eq!(m.callees[0].name.as_deref(), Some("parse"));
    assert_eq!(m.callees[0].file_path, "lib.py");
    assert_eq!(m.callees[0].call_line, 3);
    assert_eq!(m.imports, vec!["lib.py".to_string()]);
}

#[test]
fn a_lone_symbol_serializes_empty_lists_and_no_omitted() {
    let graph = build(
        vec![("a.py", facts(vec![sym("solo", 1, 3)], vec![], &[]))],
        false,
    );
    let result = neighbors(&graph, &name("solo"), None).unwrap();
    let json = serde_json::to_value(&result).unwrap();
    let group = &json["groups"][0];
    for key in ["callers", "callees", "tests", "imports", "imported_by"] {
        assert_eq!(group[key], serde_json::json!([]), "{key}");
    }
    assert!(group.get("omitted").is_none());
    assert!(json.get("file").is_none() && json.get("message").is_none());
    assert_eq!(json["target"], serde_json::json!({"name": "solo"}));
}

#[test]
fn an_unknown_name_gives_no_groups_and_a_message() {
    let result = neighbors(&sample(), &name("nope"), None).unwrap();
    assert!(result.groups.is_empty());
    assert!(result.file.is_none());
    assert_eq!(
        result.message.as_deref(),
        Some("No definition found for `nope`.")
    );
}

#[test]
fn a_line_in_a_nested_method_targets_the_method() {
    let graph = build(
        vec![(
            "a.py",
            facts(vec![sym("Box", 1, 10), sym("put", 3, 5)], vec![], &[]),
        )],
        false,
    );
    let result = neighbors(&graph, &at("a.py", 4), None).unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].definition.name, "put");
    let outer = neighbors(&graph, &at("a.py", 9), None).unwrap();
    assert_eq!(outer.groups[0].definition.name, "Box");
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(
        json["target"],
        serde_json::json!({"file_path": "a.py", "line": 4})
    );
}

#[test]
fn a_line_outside_every_symbol_reports_the_file_relations() {
    let graph = sample();
    for line in [15_i64, 0, 5000, -1, i64::from(u32::MAX) + 1] {
        let result = neighbors(&graph, &at("a.py", line), None).unwrap();
        assert!(result.groups.is_empty(), "{line}");
        let file = result.file.expect("file");
        assert_eq!(file.file_path, "a.py");
        assert_eq!(file.imports, vec!["lib.py".to_string()]);
        assert!(file.imported_by.is_empty());
        assert_eq!(
            result.message,
            Some(format!("No symbol covers a.py:{line}."))
        );
    }
    let lib = neighbors(&graph, &at("lib.py", 9), None).unwrap();
    assert_eq!(lib.file.unwrap().imported_by, vec!["a.py".to_string()]);
}

#[test]
fn an_unindexed_or_absolute_path_has_no_graph_facts() {
    let graph = sample();
    for path in ["missing.py", "/work/repo/a.py"] {
        let result = neighbors(&graph, &at(path, 3), None).unwrap();
        assert!(result.groups.is_empty());
        assert!(result.file.is_none());
        assert_eq!(
            result.message,
            Some(format!(
                "No graph facts for {path}: it is not indexed, or its language has no tags query."
            ))
        );
    }
}

#[test]
fn a_repo_labelled_path_works_on_a_merged_index() {
    let graph = build(
        vec![
            ("a/x.py", facts(vec![sym("run", 1, 5)], vec![], &[])),
            ("b/x.py", facts(vec![sym("run", 1, 5)], vec![], &[])),
        ],
        true,
    );
    let result = neighbors(&graph, &at("b/x.py", 2), None).unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.groups[0].definition.file_path, "b/x.py");
    assert_eq!(result.groups[0].imports.len(), 0);
}

#[test]
fn a_name_with_several_definitions_gets_one_group_each() {
    let graph = build(
        vec![
            ("a.py", facts(vec![sym("get", 1, 3)], vec![], &[])),
            (
                "b.py",
                facts(
                    vec![sym("get", 1, 3), sym("use_it", 5, 8)],
                    vec![call("get", 6, Some(1))],
                    &[],
                ),
            ),
        ],
        false,
    );
    let result = neighbors(&graph, &name("get"), None).unwrap();
    let files: Vec<&str> = result
        .groups
        .iter()
        .map(|g| g.definition.file_path.as_str())
        .collect();
    assert_eq!(files, vec!["a.py", "b.py"]);
}

#[test]
fn lists_past_the_limit_report_omitted_and_zero_is_rejected() {
    let mut entries = vec![("lib.py", facts(vec![sym("target", 1, 2)], vec![], &[]))];
    let names = ["c1", "c2", "c3", "c4"];
    let files = ["u1.py", "u2.py", "u3.py", "u4.py"];
    for (n, f) in names.iter().zip(files) {
        entries.push((
            f,
            facts(
                vec![sym(n, 1, 3)],
                vec![call("target", 2, Some(0))],
                &["lib"],
            ),
        ));
    }
    let graph = build(entries, false);
    let result = neighbors(&graph, &name("target"), Some(2)).unwrap();
    let g = &result.groups[0];
    assert_eq!(g.callers.len(), 2);
    assert_eq!(g.imported_by.len(), 2);
    assert_eq!(g.omitted.get("callers"), Some(&2));
    assert_eq!(g.omitted.get("imported_by"), Some(&2));
    assert_eq!(g.omitted.len(), 2);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["groups"][0]["omitted"]["callers"], 2);
    let full = neighbors(&graph, &name("target"), None).unwrap();
    assert_eq!(full.groups[0].callers.len(), 4);
    assert!(full.groups[0].omitted.is_empty());
    let err = neighbors(&graph, &name("target"), Some(0)).unwrap_err();
    assert_eq!(err, "limit must be at least 1, got 0");
}

#[test]
fn neighbors_list_every_call_line_once_per_caller() {
    let graph = build(
        vec![(
            "a.py",
            facts(
                vec![sym("f", 1, 20), sym("g", 21, 30), sym("h", 31, 40)],
                vec![
                    call("g", 5, Some(0)),
                    call("g", 9, Some(0)),
                    call("g", 12, Some(0)),
                    call("h", 7, Some(0)),
                ],
                &[],
            ),
        )],
        false,
    );
    let g = &neighbors(&graph, &name("g"), None).unwrap().groups[0];
    assert_eq!(g.callers.len(), 1);
    assert_eq!(g.callers[0].call_line, 5);
    assert_eq!(g.callers[0].call_lines, vec![5, 9, 12]);
    let h = &neighbors(&graph, &name("h"), None).unwrap().groups[0];
    assert_eq!(h.callers[0].call_lines, vec![7]);
    let f = &neighbors(&graph, &name("f"), None).unwrap().groups[0];
    assert_eq!(f.callees[0].call_lines, vec![5, 9, 12]);
    let json = serde_json::to_value(&g.callers[0]).unwrap();
    assert_eq!(json["call_lines"], serde_json::json!([5, 9, 12]));
}
