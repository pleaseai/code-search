//! Tests for `mcp_server.rs`: runtime abandonment, parameter schemas, and tool calls.

use super::*;
use std::fs;
use std::time::{Duration, Instant};
use tempfile::tempdir;

/// Stand-in for a tool handler's synchronous index/model work, which runs
/// inline on a runtime worker exactly like this.
fn synchronous_index_build() {
    std::thread::sleep(Duration::from_secs(30));
}

#[test]
fn block_then_abandon_does_not_join_a_blocked_worker() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .build()
        .unwrap();
    let start = Instant::now();
    block_then_abandon(rt, async {
        // Park a worker in synchronous work, like a handler mid index build.
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let _ = started_tx.send(());
            synchronous_index_build();
        });
        // Wait until the worker is actually inside the blocking section.
        started_rx.await.unwrap();
    });
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "runtime teardown joined the blocked worker ({:?})",
        start.elapsed()
    );
}

#[test]
fn block_then_abandon_does_not_join_a_blocked_worker_on_panic() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .build()
        .unwrap();
    let start = Instant::now();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        block_then_abandon(rt, async {
            let (started_tx, started_rx) = tokio::sync::oneshot::channel();
            tokio::spawn(async move {
                let _ = started_tx.send(());
                synchronous_index_build();
            });
            started_rx.await.unwrap();
            panic!("serve loop failed");
        })
    }));
    assert!(result.is_err());
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "unwinding joined the blocked worker ({:?})",
        start.elapsed()
    );
}

#[test]
fn search_params_deserialize_with_and_without_optionals() {
    // Only `query` is required; repo/top_k default to None.
    let minimal: SearchParams =
        serde_json::from_value(serde_json::json!({ "query": "greet" })).unwrap();
    assert_eq!(minimal.query, "greet");
    assert!(minimal.repo.is_none());
    assert!(minimal.top_k.is_none());
    assert!(minimal.content.is_none());
    // Absent max_snippet_lines → the MCP default of 10.
    assert_eq!(minimal.max_snippet_lines, Some(10));

    let full: SearchParams = serde_json::from_value(serde_json::json!({
        "query": "greet",
        "repo": "./x",
        "top_k": 3,
        "max_snippet_lines": 0
    }))
    .unwrap();
    assert_eq!(full.repo, Some(RepoSelection::from("./x")));
    assert_eq!(full.top_k, Some(3));
    assert_eq!(full.max_snippet_lines, Some(0));

    // Explicit null → None (full chunk), distinct from the absent default.
    let nulled: SearchParams = serde_json::from_value(serde_json::json!({
        "query": "greet",
        "max_snippet_lines": null
    }))
    .unwrap();
    assert!(nulled.max_snippet_lines.is_none());
    assert!(resolve_snippet_lines(nulled.max_snippet_lines).is_none());
    assert_eq!(resolve_snippet_lines(Some(3)), Some(3));
    assert_eq!(resolve_snippet_lines(Some(-4)), Some(0));
}

#[test]
fn repo_param_accepts_a_string_or_a_list() {
    let p: SearchParams =
        serde_json::from_value(serde_json::json!({ "query": "q", "repo": ["./a", "./b"] }))
            .unwrap();
    assert_eq!(
        p.repo,
        Some(RepoSelection::Many(vec!["./a".into(), "./b".into()]))
    );
    let f: FindRelatedParams = serde_json::from_value(serde_json::json!({
        "file_path": "a/x.ts",
        "line": 1,
        "repo": []
    }))
    .unwrap();
    assert_eq!(f.repo, Some(RepoSelection::Many(vec![])));
    // Anything else is still rejected at the protocol boundary.
    assert!(serde_json::from_value::<SearchParams>(
        serde_json::json!({ "query": "q", "repo": [1] })
    )
    .is_err());
}

/// Every JSON `type` a schema node admits, following `$ref` and `anyOf`.
fn schema_types(doc: &serde_json::Value, node: &serde_json::Value) -> Vec<String> {
    if let Some(reference) = node.get("$ref").and_then(|r| r.as_str()) {
        let name = reference.strip_prefix("#/$defs/").unwrap();
        return schema_types(doc, &doc["$defs"][name]);
    }
    let mut types: Vec<String> = match &node["type"] {
        serde_json::Value::String(t) => vec![t.clone()],
        serde_json::Value::Array(ts) => ts
            .iter()
            .filter_map(|t| t.as_str())
            .map(Into::into)
            .collect(),
        _ => vec![],
    };
    for branch in node["anyOf"].as_array().into_iter().flatten() {
        types.extend(schema_types(doc, branch));
    }
    types
}

#[test]
fn tool_schemas_advertise_repo_as_string_or_array() {
    for tool in CspMcpServer::tool_router().list_all() {
        let schema = serde_json::to_value(&tool.input_schema).unwrap();
        let types = schema_types(&schema, &schema["properties"]["repo"]);
        for expected in ["string", "array"] {
            assert!(
                types.iter().any(|t| t == expected),
                "{} `repo` lacks {expected}: {schema}",
                tool.name
            );
        }
    }
}

#[test]
fn find_related_params_deserialize() {
    let p: FindRelatedParams = serde_json::from_value(serde_json::json!({
        "file_path": "sample.ts",
        "line": 1
    }))
    .unwrap();
    assert_eq!(p.file_path, "sample.ts");
    assert_eq!(p.line, 1);
    assert!(p.repo.is_none());
    assert!(p.top_k.is_none());
    assert!(p.content.is_none());
}

#[test]
fn params_accept_content_selection_and_reject_unknown() {
    let s: SearchParams =
        serde_json::from_value(serde_json::json!({ "query": "q", "content": "docs" })).unwrap();
    assert_eq!(s.content, Some(ContentSelection::Docs));
    let f: FindRelatedParams = serde_json::from_value(serde_json::json!({
        "file_path": "a.ts",
        "line": 1,
        "content": "all"
    }))
    .unwrap();
    assert_eq!(f.content, Some(ContentSelection::All));
    // Only the four documented values are accepted (no `tests`, no casing).
    assert!(serde_json::from_value::<SearchParams>(
        serde_json::json!({ "query": "q", "content": "tests" })
    )
    .is_err());
    assert!(serde_json::from_value::<SearchParams>(
        serde_json::json!({ "query": "q", "content": "Docs" })
    )
    .is_err());
}

/// Resolve a schema node to the one carrying `enum`: either the node
/// itself, a `$ref` into the document's `$defs`, or the first `anyOf`
/// branch that resolves (schemars wraps `Option<Enum>` as
/// `anyOf: [{ $ref }, { type: null }]`).
fn enum_values<'a>(
    doc: &'a serde_json::Value,
    node: &'a serde_json::Value,
) -> Option<&'a Vec<serde_json::Value>> {
    if let Some(values) = node.get("enum").and_then(|e| e.as_array()) {
        return Some(values);
    }
    if let Some(reference) = node.get("$ref").and_then(|r| r.as_str()) {
        let name = reference.strip_prefix("#/$defs/")?;
        return enum_values(doc, doc.get("$defs")?.get(name)?);
    }
    node.get("anyOf")?
        .as_array()?
        .iter()
        .find_map(|branch| enum_values(doc, branch))
}

#[test]
fn tool_schemas_advertise_content_enum() {
    // The wire schema clients see must list the content selection so an
    // agent can discover the parameter without reading the README. Compare
    // the enum values structurally (through the `$ref`), not by substring.
    let expected: std::collections::BTreeSet<&str> =
        ["code", "docs", "config", "all"].into_iter().collect();
    let tools = CspMcpServer::tool_router().list_all();
    for tool in tools {
        let schema = serde_json::to_value(&tool.input_schema).unwrap();
        let content = &schema["properties"]["content"];
        assert!(
            content.is_object(),
            "{} schema lacks `content`: {schema}",
            tool.name
        );
        let values = enum_values(&schema, content)
            .unwrap_or_else(|| panic!("{} `content` has no enum: {content}", tool.name));
        let actual: std::collections::BTreeSet<&str> = values
            .iter()
            .map(|v| {
                v.as_str().unwrap_or_else(|| {
                    panic!("{} `content` enum has non-string value: {v}", tool.name)
                })
            })
            .collect();
        assert_eq!(actual, expected, "{} `content` enum", tool.name);
    }
}

#[test]
fn get_info_advertises_tools_and_instructions() {
    let server = CspMcpServer::new(None, None, vec![ContentType::Code]);
    let info = server.get_info();
    assert!(info.capabilities.tools.is_some());
    assert_eq!(info.instructions.as_deref(), Some(SERVER_INSTRUCTIONS));
    // `initialize.serverInfo` names csp, not the rmcp crate (semble#294).
    assert_eq!(info.server_info.name, "csp");
    assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
}

/// A temp dir with one indexable source file used as the default source.
fn sample_source() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("sample.ts"),
        "export function greet(name: string) { return `hi ${name}` }\n",
    )
    .unwrap();
    dir
}

/// A code-only server over `source` whose index cache lives under
/// `cache_home` instead of the real `~/.csp`, with savings telemetry off.
fn isolated_server(source: &std::path::Path, cache_home: &std::path::Path) -> CspMcpServer {
    CspMcpServer::for_test(
        Some(source.to_string_lossy().into_owned()),
        Box::new(DiskLoadOrBuild::with_base_dir(cache_home)),
    )
}

#[tokio::test]
async fn search_tool_call_returns_json_payload() {
    let dir = sample_source();
    let cache_home = tempdir().unwrap();
    let server = isolated_server(dir.path(), cache_home.path());
    let result = server
        .search(Parameters(SearchParams {
            query: "greet".to_string(),
            repo: None,
            top_k: Some(5),
            max_snippet_lines: None,
            content: None,
            signals: None,
        }))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    // The tool body wraps the wire JSON from `search_tool` as text content.
    let text = match &result.content[0].raw {
        rmcp::model::RawContent::Text(t) => t.text.clone(),
        _ => panic!("expected text content"),
    };
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(value.get("results").is_some() || value.get("error").is_some());
    // The build was persisted under the injected cache home (#103).
    let entries = fs::read_dir(cache_home.path().join("index")).unwrap();
    assert_eq!(entries.count(), 1);
}

/// Extract the text payload of a tool result as parsed JSON.
fn payload(result: &CallToolResult) -> serde_json::Value {
    let text = match &result.content[0].raw {
        rmcp::model::RawContent::Text(t) => t.text.clone(),
        _ => panic!("expected text content"),
    };
    serde_json::from_str(&text).unwrap()
}

/// File paths of every result in a search payload.
fn result_paths(value: &serde_json::Value) -> Vec<String> {
    value["results"]
        .as_array()
        .map(|r| {
            r.iter()
                .map(|e| e["file_path"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn search_tool_call_honors_per_call_content() {
    // A code-only server (the default) whose repo also holds a doc file.
    let dir = sample_source();
    fs::write(
        dir.path().join("README.md"),
        "# Guide\n\nHow to greet a user by name from the command line.\n",
    )
    .unwrap();
    let cache_home = tempdir().unwrap();
    let server = isolated_server(dir.path(), cache_home.path());
    let call = |content: Option<ContentSelection>| {
        server.search(Parameters(SearchParams {
            query: "greet".to_string(),
            repo: None,
            top_k: Some(5),
            max_snippet_lines: Some(0),
            content,
            signals: None,
        }))
    };

    // Omitted → the server default (code): only sample.ts is indexed.
    let paths = result_paths(&payload(&call(None).await.unwrap()));
    assert!(!paths.is_empty());
    assert!(paths.iter().all(|p| p == "sample.ts"), "{paths:?}");

    // `docs` on the same repo → a separate docs-only index.
    let paths = result_paths(&payload(&call(Some(ContentSelection::Docs)).await.unwrap()));
    assert!(!paths.is_empty());
    assert!(paths.iter().all(|p| p == "README.md"), "{paths:?}");

    // `all` → both files are searchable in one index.
    let paths = result_paths(&payload(&call(Some(ContentSelection::All)).await.unwrap()));
    assert!(paths.iter().any(|p| p == "sample.ts"), "{paths:?}");
    assert!(paths.iter().any(|p| p == "README.md"), "{paths:?}");

    // Three distinct content selections → three cached entries.
    assert_eq!(server.cache.lock().await.size(), 3);
}

#[tokio::test]
async fn find_related_tool_call_reports_missing_chunk() {
    let dir = sample_source();
    let cache_home = tempdir().unwrap();
    let server = isolated_server(dir.path(), cache_home.path());
    let result = server
        .find_related(Parameters(FindRelatedParams {
            file_path: "nope.ts".to_string(),
            line: 1,
            repo: None,
            top_k: Some(5),
            max_snippet_lines: None,
            content: None,
            signals: None,
        }))
        .await
        .unwrap();
    assert_eq!(result.is_error, Some(false));
    let text = match &result.content[0].raw {
        rmcp::model::RawContent::Text(t) => t.text.clone(),
        _ => panic!("expected text content"),
    };
    // No chunk at nope.ts:1 → an error payload (string), not a hard failure.
    assert!(text.contains("error") || text.contains("No "));
}

#[test]
fn graph_tools_are_listed_with_instructions() {
    let tools = CspMcpServer::tool_router().list_all();
    let names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
    for expected in ["def", "neighbors", "impact"] {
        assert!(names.iter().any(|n| n == expected), "{names:?}");
    }
    for tool in tools
        .iter()
        .filter(|t| ["def", "neighbors", "impact"].contains(&t.name.as_ref()))
    {
        let description = tool.description.as_deref().unwrap_or_default();
        assert!(description.contains("resolved by name"), "{}", tool.name);
        assert!(description.contains("code only"), "{}", tool.name);
    }
    for name in ["`def`", "`neighbors`", "`impact`"] {
        assert!(SERVER_INSTRUCTIONS.contains(name), "{name}");
    }
    assert!(SERVER_INSTRUCTIONS.contains("resolved by name"));
}

/// Two code repos whose `handle` functions are called from their own files.
fn call_repo(root: &std::path::Path, name: &str) -> std::path::PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("svc.py"),
        "def handle(request):\n    return request\n",
    )
    .unwrap();
    fs::write(
        dir.join("entry.py"),
        "def entry(request):\n    return handle(request)\n",
    )
    .unwrap();
    dir
}

fn text_of(result: &CallToolResult) -> String {
    match &result.content[0].raw {
        rmcp::model::RawContent::Text(t) => t.text.clone(),
        _ => panic!("expected text content"),
    }
}

#[tokio::test]
async fn graph_tool_calls_label_a_merged_selection() {
    let root = tempdir().unwrap();
    let api = call_repo(root.path(), "api");
    let web = call_repo(root.path(), "web");
    let cache_home = tempdir().unwrap();
    let server = isolated_server(&api, cache_home.path());
    let repo = RepoSelection::Many(vec![
        api.to_string_lossy().into_owned(),
        web.to_string_lossy().into_owned(),
    ]);

    let def = server
        .def(Parameters(DefParams {
            name: "handle".into(),
            repo: Some(repo.clone()),
            content: None,
        }))
        .await
        .unwrap();
    let def = payload(&def);
    let paths: Vec<&str> = def["definitions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["file_path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["api/svc.py", "web/svc.py"]);

    let neighbors = server
        .neighbors(Parameters(NeighborsParams {
            name: Some("handle".into()),
            file_path: None,
            line: None,
            limit: None,
            repo: Some(repo.clone()),
            content: None,
        }))
        .await
        .unwrap();
    let neighbors = payload(&neighbors);
    for (group, label) in neighbors["groups"]
        .as_array()
        .unwrap()
        .iter()
        .zip(["api", "web"])
    {
        let callers = group["callers"].as_array().unwrap();
        assert_eq!(callers.len(), 1);
        assert_eq!(callers[0]["file_path"], format!("{label}/entry.py"));
    }

    let impact = server
        .impact(Parameters(ImpactParams {
            name: Some("handle".into()),
            file_path: None,
            line: None,
            depth: Some(0),
            min_confidence: None,
            limit: None,
            repo: Some(repo),
            content: None,
        }))
        .await
        .unwrap();
    assert_eq!(text_of(&impact), "depth must be between 1 and 10, got 0");
}

#[test]
fn signals_param_defaults_to_off_for_search_and_find_related() {
    let s: SearchParams = serde_json::from_value(serde_json::json!({ "query": "q" })).unwrap();
    assert_eq!(s.signals, None);
    let s: SearchParams =
        serde_json::from_value(serde_json::json!({ "query": "q", "signals": true })).unwrap();
    assert_eq!(s.signals, Some(true));
    let f: FindRelatedParams =
        serde_json::from_value(serde_json::json!({ "file_path": "a", "line": 1 })).unwrap();
    assert_eq!(f.signals, None);
    let f: FindRelatedParams =
        serde_json::from_value(serde_json::json!({ "file_path": "a", "line": 1, "signals": true }))
            .unwrap();
    assert_eq!(f.signals, Some(true));
}

#[test]
fn tool_schemas_advertise_the_signals_param() {
    let tools = CspMcpServer::tool_router().list_all();
    for name in ["search", "find_related"] {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        let schema = serde_json::to_value(&tool.input_schema).unwrap();
        assert!(
            schema["properties"]["signals"].is_object(),
            "{name}: {schema}"
        );
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        assert!(
            !required.iter().any(|r| r == "signals"),
            "{name} requires signals"
        );
    }
}

#[tokio::test]
async fn signals_param_reaches_the_tool_output() {
    let dir = sample_source();
    fs::write(
        dir.path().join("other.ts"),
        "export function farewell(name: string) { return `bye ${name}` }\n",
    )
    .unwrap();
    let cache_home = tempdir().unwrap();
    let server = isolated_server(dir.path(), cache_home.path());
    let search = |signals: Option<bool>| {
        server.search(Parameters(SearchParams {
            query: "greet".to_string(),
            repo: None,
            top_k: Some(5),
            max_snippet_lines: Some(0),
            content: None,
            signals,
        }))
    };
    let related = |signals: Option<bool>| {
        server.find_related(Parameters(FindRelatedParams {
            file_path: "sample.ts".to_string(),
            line: 1,
            repo: None,
            top_k: Some(5),
            max_snippet_lines: Some(0),
            content: None,
            signals,
        }))
    };

    // Absent and explicit false leave the payload untouched.
    let off = payload(&search(None).await.unwrap());
    assert_eq!(off, payload(&search(Some(false)).await.unwrap()));
    assert!(off["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r.get("signals").is_none()));

    // On: every search result carries a `signals` array.
    let on = payload(&search(Some(true)).await.unwrap());
    let results = on["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(results.iter().all(|r| r["signals"].is_array()));

    // find_related reports `[]` per result (no ranking pipeline to explain).
    let on = payload(&related(Some(true)).await.unwrap());
    let results = on["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert!(results
        .iter()
        .all(|r| r["signals"] == serde_json::json!([])));
    let off = payload(&related(None).await.unwrap());
    assert!(off["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r.get("signals").is_none()));
}
