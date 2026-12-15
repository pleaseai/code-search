use super::tests::{call, file, graph_of, sym};
use super::*;

fn importing(imports: &[&str], symbols: Vec<GraphSymbol>) -> FileGraph {
    FileGraph {
        imports: imports.iter().map(|s| s.to_string()).collect(),
        ..file(symbols, vec![])
    }
}

fn names_of(graph: &CallGraph, ids: &[SymbolId]) -> Vec<(String, u32)> {
    ids.iter()
        .map(|&id| {
            (
                graph.files[id.file as usize].clone(),
                graph.symbol(id).unwrap().line,
            )
        })
        .collect()
}

#[test]
fn definitions_list_a_name_across_files_in_path_then_line_order() {
    let (graphs, chunks) = graph_of(vec![
        (
            "b.py",
            file(vec![sym("get", 9, 12), sym("get", 1, 3)], vec![]),
        ),
        (
            "a.py",
            file(vec![sym("get", 5, 6), sym("Get", 1, 2)], vec![]),
        ),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(
        names_of(&graph, graph.definitions("get")),
        vec![
            ("a.py".to_string(), 5),
            ("b.py".to_string(), 1),
            ("b.py".to_string(), 9)
        ]
    );
    assert_eq!(graph.definitions("Get").len(), 1);
    assert!(graph.definitions("missing").is_empty());
}

#[test]
fn imports_and_imported_by_are_symmetric_sorted_and_without_self() {
    let (graphs, chunks) = graph_of(vec![
        (
            "pkg/a.py",
            importing(&["pkg.c", "pkg.b", "pkg.a"], vec![sym("a", 1, 2)]),
        ),
        ("pkg/b.py", importing(&["pkg.c"], vec![sym("b", 1, 2)])),
        ("pkg/c.py", importing(&[], vec![sym("c", 1, 2)])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(graph.imports(0), &[1, 2]);
    assert_eq!(graph.imports(1), &[2]);
    assert!(graph.imports(2).is_empty());
    assert!(graph.imported_by(0).is_empty());
    assert_eq!(graph.imported_by(1), &[0]);
    assert_eq!(graph.imported_by(2), &[0, 1]);
    assert!(graph.imports(99).is_empty() && graph.imported_by(99).is_empty());
}

#[test]
fn a_merged_index_lists_both_repos_but_never_links_imports_across_them() {
    let (graphs, chunks) = graph_of(vec![
        ("a/m.py", importing(&["m"], vec![sym("run", 1, 2)])),
        ("a/x.py", importing(&["m"], vec![sym("run", 1, 2)])),
        ("b/m.py", importing(&[], vec![sym("run", 1, 2)])),
    ]);
    let graph = resolve(&graphs, &chunks, true);
    assert_eq!(
        names_of(&graph, graph.definitions("run")),
        vec![
            ("a/m.py".to_string(), 1),
            ("a/x.py".to_string(), 1),
            ("b/m.py".to_string(), 1)
        ]
    );
    let b = graph.file_id("b/m.py").unwrap();
    assert!(graph.imported_by(b).is_empty());
    let (am, ax) = (
        graph.file_id("a/m.py").unwrap(),
        graph.file_id("a/x.py").unwrap(),
    );
    assert_eq!(graph.imports(ax), &[am]);
    assert_eq!(graph.imported_by(am), &[ax]);
}

#[test]
fn file_id_treats_both_separators_alike() {
    let (graphs, chunks) = graph_of(vec![
        ("src/lib/a.py", file(vec![sym("f", 1, 2)], vec![])),
        ("src/z.py", file(vec![], vec![call("f", 1, None)])),
    ]);
    let graph = resolve(&graphs, &chunks, false);
    assert_eq!(graph.file_id("src/lib/a.py"), Some(0));
    assert_eq!(graph.file_id("src\\lib\\a.py"), Some(0));
    assert_eq!(graph.file_id("src\\z.py"), Some(1));
    assert_eq!(graph.file_id("src/lib/b.py"), None);
    assert_eq!(graph.file_id("/abs/src/lib/a.py"), None);
}

#[test]
fn symbol_at_picks_the_innermost_symbol_and_none_outside() {
    // class Box (1-10) with method put (3-5) and method get (6-8).
    let (graphs, chunks) = graph_of(vec![(
        "a.py",
        file(
            vec![sym("Box", 1, 10), sym("put", 3, 5), sym("get", 6, 8)],
            vec![],
        ),
    )]);
    let graph = resolve(&graphs, &chunks, false);
    let name_at = |line| {
        graph
            .symbol_at(0, line)
            .map(|id| graph.symbol(id).unwrap().name.clone())
    };
    assert_eq!(name_at(1).as_deref(), Some("Box"));
    assert_eq!(name_at(4).as_deref(), Some("put"));
    assert_eq!(name_at(5).as_deref(), Some("put"));
    assert_eq!(name_at(6).as_deref(), Some("get"));
    assert_eq!(name_at(9).as_deref(), Some("Box"));
    assert_eq!(name_at(10).as_deref(), Some("Box"));
    assert_eq!(name_at(11), None);
    assert_eq!(name_at(0), None);
    assert_eq!(graph.symbol_at(7, 4), None);
}

#[test]
fn symbol_at_breaks_span_ties_by_later_start_then_lower_index() {
    let (graphs, chunks) = graph_of(vec![(
        "a.py",
        file(vec![sym("x", 1, 3), sym("y", 2, 4), sym("z", 2, 4)], vec![]),
    )]);
    let graph = resolve(&graphs, &chunks, false);
    // Line 3 is in all three, each spanning 2: the later start wins, and of
    // the two starting at 2 the lower index.
    assert_eq!(graph.symbol_at(0, 3), Some(SymbolId { file: 0, symbol: 1 }));
    assert_eq!(graph.symbol_at(0, 1), Some(SymbolId { file: 0, symbol: 0 }));
}
