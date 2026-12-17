use super::graph_query_tests::{at, build, call, facts, name, sym, test_facts};
use super::*;

fn run(graph: &CallGraph, target: &SymbolTarget) -> ImpactResult {
    impact(graph, target, &ImpactOptions::default()).unwrap()
}

fn opts(depth: Option<i64>, min: Option<f64>, limit: Option<usize>) -> ImpactOptions {
    ImpactOptions {
        depth,
        min_confidence: min,
        limit,
    }
}

/// (name, distance, test, via name) of the first group's callers.
fn summary(result: &ImpactResult) -> Vec<(String, u32, bool, String)> {
    result.groups[0]
        .callers
        .iter()
        .map(|c| {
            (
                c.caller.name.clone().unwrap_or_default(),
                c.distance,
                c.test,
                c.via.name.clone(),
            )
        })
        .collect()
}

/// A chain `t0 <- t1 <- ... <- tN`: each `ti` calls `t(i-1)`, each in its own file.
fn chain(len: usize) -> CallGraph {
    let mut entries = vec![("f0.py", facts(vec![sym("t0", 1, 3)], vec![], &[]))];
    let files: Vec<String> = (0..=len).map(|i| format!("f{i}.py")).collect();
    let names: Vec<String> = (0..=len).map(|i| format!("t{i}")).collect();
    for i in 1..=len {
        entries.push((
            files[i].as_str(),
            facts(
                vec![sym(&names[i], 1, 3)],
                vec![call(&names[i - 1], 2, Some(0))],
                &[],
            ),
        ));
    }
    // `entries` borrows `files`; build before they drop.
    build(entries, false)
}

#[test]
fn a_test_two_hops_away_is_marked_and_names_its_via() {
    let graph = build(
        vec![
            (
                "lib.py",
                facts(
                    vec![sym("target", 1, 3), sym("f", 5, 8)],
                    vec![call("target", 6, Some(1))],
                    &[],
                ),
            ),
            (
                "tests/test_lib.py",
                test_facts(vec![sym("test_f", 1, 4)], vec![call("f", 2, Some(0))]),
            ),
        ],
        false,
    );
    let result = run(&graph, &name("target"));
    assert_eq!(
        summary(&result),
        vec![
            ("f".to_string(), 1, false, "target".to_string()),
            ("test_f".to_string(), 2, true, "f".to_string()),
        ]
    );
    let via = &result.groups[0].callers[1].via;
    assert_eq!((via.file_path.as_str(), via.line), ("lib.py", 5));
    assert_eq!(result.groups[0].callers[1].caller.confidence, 1.0);
}

fn ambiguous() -> CallGraph {
    // `mid` calls `dup`, defined in two unrelated files: two 0.5 edges.
    // `top` calls `mid` (1.0).
    build(
        vec![
            ("a.py", facts(vec![sym("dup", 1, 3)], vec![], &[])),
            ("b.py", facts(vec![sym("dup", 1, 3)], vec![], &[])),
            (
                "m.py",
                facts(vec![sym("mid", 1, 4)], vec![call("dup", 2, Some(0))], &[]),
            ),
            (
                "t.py",
                facts(vec![sym("top", 1, 4)], vec![call("mid", 2, Some(0))], &[]),
            ),
        ],
        false,
    )
}

#[test]
fn a_low_confidence_edge_is_followed_only_when_allowed() {
    let graph = ambiguous();
    let target = at("a.py", 2);
    assert!(run(&graph, &target).groups[0].callers.is_empty());
    for min in [0.5, 0.0] {
        let r = impact(&graph, &target, &opts(None, Some(min), None)).unwrap();
        let names: Vec<_> = summary(&r).into_iter().map(|s| (s.0, s.1)).collect();
        assert_eq!(
            names,
            vec![("mid".to_string(), 1), ("top".to_string(), 2)],
            "{min}"
        );
        assert_eq!(r.groups[0].callers[0].caller.confidence, 0.5);
    }
}

#[test]
fn a_cycle_lists_each_symbol_once_at_its_shortest_distance() {
    let graph = build(
        vec![
            ("t.py", facts(vec![sym("target", 1, 3)], vec![], &[])),
            (
                "a.py",
                facts(
                    vec![sym("a", 1, 5)],
                    vec![call("b", 2, Some(0)), call("target", 3, Some(0))],
                    &[],
                ),
            ),
            (
                "b.py",
                facts(vec![sym("b", 1, 5)], vec![call("a", 2, Some(0))], &[]),
            ),
        ],
        false,
    );
    let r = impact(&graph, &name("target"), &opts(Some(10), None, None)).unwrap();
    assert_eq!(
        summary(&r),
        vec![
            ("a".to_string(), 1, false, "target".to_string()),
            ("b".to_string(), 2, false, "a".to_string()),
        ]
    );
}

#[test]
fn depth_limits_the_walk() {
    let graph = chain(5);
    let r = run(&graph, &name("t0"));
    assert_eq!(r.depth, 3);
    assert_eq!(r.groups[0].callers.len(), 3);
    let r5 = impact(&graph, &name("t0"), &opts(Some(5), None, None)).unwrap();
    assert_eq!(r5.groups[0].callers.len(), 5);
    let r1 = impact(&graph, &name("t0"), &opts(Some(1), None, None)).unwrap();
    assert_eq!(r1.groups[0].callers.len(), 1);
}

#[test]
fn out_of_range_options_are_rejected_with_the_range() {
    let graph = chain(2);
    let t = name("t0");
    for depth in [0, 11, -1] {
        let e = impact(&graph, &t, &opts(Some(depth), None, None)).unwrap_err();
        assert_eq!(e, format!("depth must be between 1 and 10, got {depth}"));
    }
    for min in [-0.1, 1.5, f64::NAN] {
        let e = impact(&graph, &t, &opts(None, Some(min), None)).unwrap_err();
        assert!(
            e.starts_with("min_confidence must be between 0 and 1, got "),
            "{e}"
        );
    }
    assert_eq!(
        impact(&graph, &t, &opts(None, Some(1.5), None)).unwrap_err(),
        "min_confidence must be between 0 and 1, got 1.5"
    );
    assert_eq!(
        impact(&graph, &t, &opts(None, None, Some(0))).unwrap_err(),
        "limit must be at least 1, got 0"
    );
    assert!(impact(&graph, &t, &opts(Some(10), Some(0.0), Some(1))).is_ok());
    assert!(impact(&graph, &t, &opts(Some(1), Some(1.0), None)).is_ok());
}

#[test]
fn the_limit_keeps_the_nearest_and_counts_the_rest() {
    let graph = chain(4);
    let r = impact(&graph, &name("t0"), &opts(Some(4), None, Some(2))).unwrap();
    let g = &r.groups[0];
    assert_eq!(g.callers.len(), 2);
    assert_eq!(g.omitted, 2);
    assert_eq!(
        g.callers.iter().map(|c| c.distance).collect::<Vec<_>>(),
        vec![1, 2]
    );
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["groups"][0]["omitted"], 2);
    let all = run(&graph, &name("t0"));
    assert_eq!(all.groups[0].omitted, 0);
    assert!(serde_json::to_value(&all).unwrap()["groups"][0]
        .get("omitted")
        .is_none());
}

#[test]
fn two_definitions_give_two_groups() {
    let graph = build(
        vec![
            ("a.py", facts(vec![sym("get", 1, 3)], vec![], &[])),
            ("b.py", facts(vec![sym("get", 1, 3)], vec![], &[])),
            (
                "c.py",
                facts(
                    vec![sym("use_it", 1, 4)],
                    vec![call("get", 2, Some(0))],
                    &["a"],
                ),
            ),
        ],
        false,
    );
    let r = impact(&graph, &name("get"), &opts(None, Some(0.0), None)).unwrap();
    assert_eq!(r.groups.len(), 2);
    assert_eq!(r.groups[0].definition.file_path, "a.py");
    assert_eq!(r.groups[1].definition.file_path, "b.py");
}

#[test]
fn a_position_outside_every_symbol_gives_a_message() {
    let graph = chain(2);
    let r = run(&graph, &at("f0.py", 50));
    assert!(r.groups.is_empty());
    assert_eq!(r.message.as_deref(), Some("No symbol covers f0.py:50."));
    let unknown = run(&graph, &at("nope.py", 1));
    assert!(unknown
        .message
        .unwrap()
        .starts_with("No graph facts for nope.py"));
    let unnamed = run(&graph, &name("zzz"));
    assert_eq!(
        unnamed.message.as_deref(),
        Some("No definition found for `zzz`.")
    );
}

#[test]
fn defaults_are_reported_in_the_json() {
    let json = serde_json::to_value(run(&chain(1), &name("t0"))).unwrap();
    assert_eq!(json["depth"], 3);
    assert_eq!(json["min_confidence"], 0.8);
    assert_eq!(json["limit"], 50);
    assert_eq!(json["target"], serde_json::json!({"name": "t0"}));
    let first = &json["groups"][0]["callers"][0];
    assert_eq!(first["distance"], 1);
    assert_eq!(first["test"], false);
    assert_eq!(first["via"]["name"], "t0");
}

#[test]
fn equal_distance_arrivals_keep_the_strongest_edge() {
    // `top` reaches the target at distance 2 through `zed` (edge 1.0) and
    // through the two ambiguous `a` definitions (edges 0.5, and they sort
    // earlier by path): the 1.0 edge wins.
    let to_target = || vec![call("target", 2, Some(0))];
    let graph = build(
        vec![
            ("t.py", facts(vec![sym("target", 1, 3)], vec![], &[])),
            ("a.py", facts(vec![sym("a", 1, 3)], to_target(), &[])),
            ("a2.py", facts(vec![sym("a", 1, 3)], to_target(), &[])),
            ("z.py", facts(vec![sym("zed", 1, 3)], to_target(), &[])),
            (
                "top.py",
                facts(
                    vec![sym("top", 1, 6)],
                    vec![call("a", 2, Some(0)), call("zed", 3, Some(0))],
                    &[],
                ),
            ),
        ],
        false,
    );
    let r = impact(&graph, &name("target"), &opts(None, Some(0.0), None)).unwrap();
    let tops: Vec<_> = r.groups[0]
        .callers
        .iter()
        .filter(|c| c.caller.name.as_deref() == Some("top"))
        .collect();
    assert_eq!(tops.len(), 1);
    assert_eq!(tops[0].distance, 2);
    assert_eq!(tops[0].caller.confidence, 1.0);
    assert_eq!(tops[0].via.name, "zed");
}

#[test]
fn a_file_level_caller_is_listed_and_not_expanded() {
    let graph = build(
        vec![
            ("lib.py", facts(vec![sym("target", 1, 3)], vec![], &[])),
            // A module-level call in m.py; `outer` calls nothing in m.py but
            // would reach it if file-level callers were expanded.
            (
                "m.py",
                facts(vec![sym("setup", 5, 8)], vec![call("target", 2, None)], &[]),
            ),
            (
                "x.py",
                facts(
                    vec![sym("outer", 1, 4)],
                    vec![call("setup", 2, Some(0))],
                    &[],
                ),
            ),
        ],
        false,
    );
    let r = run(&graph, &name("target"));
    let callers = &r.groups[0].callers;
    assert_eq!(callers.len(), 1);
    assert_eq!(callers[0].caller.name, None);
    assert_eq!(callers[0].caller.kind, None);
    assert_eq!(callers[0].caller.file_path, "m.py");
    assert_eq!(callers[0].caller.line, 2);
    assert_eq!(callers[0].distance, 1);
}

#[test]
fn a_zero_confidence_floor_walks_a_cycle_of_ambiguous_edges_once() {
    // `ping` and `pong` are each defined in two files, so every call between
    // them is a 1/2 edge. `ping`(a) calls `pong`, and `pong`(c) calls `ping`:
    // a cycle that only a floor of 0 follows.
    let graph = build(
        vec![
            (
                "a.py",
                facts(vec![sym("ping", 1, 3)], vec![call("pong", 2, Some(0))], &[]),
            ),
            ("b.py", facts(vec![sym("ping", 1, 3)], vec![], &[])),
            (
                "c.py",
                facts(vec![sym("pong", 1, 3)], vec![call("ping", 2, Some(0))], &[]),
            ),
            ("d.py", facts(vec![sym("pong", 1, 3)], vec![], &[])),
        ],
        false,
    );
    let target = at("d.py", 2);
    assert!(run(&graph, &target).groups[0].callers.is_empty());
    for depth in [3, 10] {
        let r = impact(&graph, &target, &opts(Some(depth), Some(0.0), Some(100))).unwrap();
        let found: Vec<(String, String, u32, f64)> = r.groups[0]
            .callers
            .iter()
            .map(|c| {
                (
                    c.caller.name.clone().unwrap(),
                    c.caller.file_path.clone(),
                    c.distance,
                    c.caller.confidence,
                )
            })
            .collect();
        assert_eq!(
            found,
            vec![
                ("ping".to_string(), "a.py".to_string(), 1, 0.5),
                ("pong".to_string(), "c.py".to_string(), 2, 0.5),
            ],
            "depth {depth}"
        );
    }
}

#[test]
fn two_runs_serialize_identically() {
    let graph = ambiguous();
    let o = opts(Some(5), Some(0.0), None);
    let render =
        || serde_json::to_string_pretty(&impact(&graph, &name("dup"), &o).unwrap()).unwrap();
    assert_eq!(render(), render());
}

#[test]
fn an_impact_caller_lists_every_call_line() {
    let graph = build(
        vec![(
            "a.py",
            facts(
                vec![sym("f", 1, 20), sym("g", 21, 30)],
                vec![call("g", 12, Some(0)), call("g", 5, Some(0))],
                &[],
            ),
        )],
        false,
    );
    let result = run(&graph, &name("g"));
    let caller = &result.groups[0].callers[0].caller;
    assert_eq!(caller.call_line, 5);
    assert_eq!(caller.call_lines, vec![5, 12]);
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(
        json["groups"][0]["callers"][0]["call_lines"],
        serde_json::json!([5, 12])
    );
}
