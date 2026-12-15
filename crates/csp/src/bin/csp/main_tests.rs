//! Tests for `main.rs`: `--content` resolution and subcommand dispatch.

use super::*;
use tempfile::tempdir;

#[test]
fn resolve_content_defaults_to_code() {
    assert_eq!(resolve_content(&[]), vec![ContentType::Code]);
}

#[test]
fn resolve_content_all_expands() {
    assert_eq!(
        resolve_content(&[ContentFilter::All]),
        vec![ContentType::Code, ContentType::Docs, ContentType::Config]
    );
}

#[test]
fn resolve_content_dedups() {
    assert_eq!(
        resolve_content(&[ContentFilter::Docs, ContentFilter::Docs]),
        vec![ContentType::Docs]
    );
    assert_eq!(
        resolve_content(&[ContentFilter::Config, ContentFilter::Code]),
        vec![ContentType::Code, ContentType::Config]
    );
}

/// The pre-#200 first-seen dedup, kept to prove the switch to canonical
/// order leaves the on-disk and MCP cache keys unchanged.
fn first_seen(filters: &[ContentFilter]) -> Vec<ContentType> {
    if filters.is_empty() || filters.contains(&ContentFilter::All) {
        return resolve_content(filters);
    }
    let mut out = Vec::new();
    for f in filters {
        let ct = resolve_content(std::slice::from_ref(f))[0];
        if !out.contains(&ct) {
            out.push(ct);
        }
    }
    out
}

#[test]
fn resolve_content_keeps_cache_keys_for_every_flag_combination() {
    use csp::indexing::cache::{resolve_cache_dir, CacheLocation};
    use csp::mcp::normalize_content;
    use ContentFilter::{All, Code, Config, Docs};
    let loc = CacheLocation {
        base_dir: Some("/h/.csp".into()),
        git_ref: None,
    };
    // Every flag sequence up to length 3, so orders and repeats are covered.
    let flags = [Code, Docs, Config, All];
    let mut combos: Vec<Vec<ContentFilter>> = vec![vec![]];
    let mut last = combos.clone();
    for _ in 0..3 {
        last = last
            .iter()
            .flat_map(|c| flags.iter().map(move |&f| [c.as_slice(), &[f]].concat()))
            .collect();
        combos.extend(last.iter().cloned());
    }
    for combo in &combos {
        let (old, new) = (first_seen(combo), resolve_content(combo));
        assert_eq!(new, ContentType::normalize(&new), "{combo:?}");
        assert_eq!(
            resolve_cache_dir("/repo", &new, &loc),
            resolve_cache_dir("/repo", &old, &loc),
            "{combo:?}"
        );
        assert_eq!(
            normalize_content(&new),
            normalize_content(&old),
            "{combo:?}"
        );
    }
}

pub(crate) fn build_index_dir() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    std::fs::write(
        dir.path().join("sample.ts"),
        "export function greet(name: string) { return `hi ${name}` }\n",
    )
    .unwrap();
    dir
}

#[test]
fn dispatch_savings_succeeds() {
    // format_savings_report only reads (a possibly-absent) savings file.
    assert_eq!(dispatch(Command::Savings { verbose: true }), EXIT_SUCCESS);
}

/// Build a pre-built index into `out_dir` via the `index` subcommand.
fn index_to(out_dir: &Path, src_dir: &Path) -> u8 {
    dispatch(Command::Index {
        path: Some(src_dir.to_string_lossy().into_owned()),
        out: Some(out_dir.to_string_lossy().into_owned()),
        content: vec![],
    })
}

#[test]
fn dispatch_index_requires_out() {
    let src = build_index_dir();
    let code = dispatch(Command::Index {
        path: Some(src.path().to_string_lossy().into_owned()),
        out: None,
        content: vec![],
    });
    assert_eq!(code, EXIT_FAILURE);
}

#[test]
fn dispatch_index_then_search_and_find_related() {
    // Keep everything on an explicit --index path so the test never writes
    // to the global ~/.csp auto-cache, and redirect savings telemetry to a
    // temp file so it never touches the real ~/.csp/savings.jsonl.
    let src = build_index_dir();
    let out = tempdir().unwrap();
    let stats_file = out.path().join("savings.jsonl");

    assert_eq!(index_to(out.path(), src.path()), EXIT_SUCCESS);

    let idx_path = out.path().to_string_lossy().into_owned();
    let search = dispatch_with_stats(
        Command::Search {
            query: "greet".to_string(),
            paths: vec![],
            top_k: Some(5),
            max_snippet_lines: None,
            content: vec![],
            index: Some(idx_path.clone()),
            git_ref: None,
            signals: false,
        },
        &stats_file,
    );
    assert_eq!(search, EXIT_SUCCESS);

    // sample.ts:1 has an indexable chunk → find-related succeeds.
    let related = dispatch_with_stats(
        Command::FindRelated {
            file: "sample.ts".to_string(),
            line: "1".to_string(),
            paths: vec![],
            top_k: Some(5),
            max_snippet_lines: None,
            content: vec![],
            index: Some(idx_path.clone()),
            git_ref: None,
            signals: false,
        },
        &stats_file,
    );
    assert_eq!(related, EXIT_SUCCESS);

    // A non-integer line is a caller error → failure exit.
    let bad = dispatch_with_stats(
        Command::FindRelated {
            file: "sample.ts".to_string(),
            line: "abc".to_string(),
            paths: vec![],
            top_k: Some(5),
            max_snippet_lines: None,
            content: vec![],
            index: Some(idx_path),
            git_ref: None,
            signals: false,
        },
        &stats_file,
    );
    assert_eq!(bad, EXIT_FAILURE);

    // The two successful calls appended one savings record each.
    let recorded = std::fs::read_to_string(&stats_file).unwrap();
    assert_eq!(recorded.lines().filter(|l| !l.is_empty()).count(), 2);
}

/// Source tree with two files, `a.ts` (left unchanged) and `b.ts` (edited).
fn two_file_src() -> tempfile::TempDir {
    let src = tempdir().unwrap();
    std::fs::write(src.path().join("a.ts"), "function alpha() { return 1 }\n").unwrap();
    std::fs::write(src.path().join("b.ts"), "function beta() { return 2 }\n").unwrap();
    src
}

/// Append a sentinel to `a.ts`'s persisted chunk: it can only reach a rebuilt
/// index by being reused from the seed.
fn plant_sentinel(out_dir: &Path) {
    let path = out_dir.join("chunks.json");
    let mut chunks: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let a = chunks
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["filePath"] == "a.ts")
        .unwrap();
    a["content"] = serde_json::json!(format!("{}/*reused*/", a["content"].as_str().unwrap()));
    std::fs::write(&path, chunks.to_string()).unwrap();
}

/// The persisted content of `file`'s chunk in `out_dir`.
fn chunk_content(out_dir: &Path, file: &str) -> String {
    let raw = std::fs::read_to_string(out_dir.join("chunks.json")).unwrap();
    let chunks: serde_json::Value = serde_json::from_str(&raw).unwrap();
    chunks
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["filePath"] == file)
        .unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn dispatch_index_reuses_unchanged_files_from_out() {
    let src = two_file_src();
    let out = tempdir().unwrap();
    assert_eq!(index_to(out.path(), src.path()), EXIT_SUCCESS);
    plant_sentinel(out.path());

    std::fs::write(src.path().join("b.ts"), "function beta() { return 22 }\n").unwrap();
    assert_eq!(index_to(out.path(), src.path()), EXIT_SUCCESS);

    assert!(chunk_content(out.path(), "a.ts").ends_with("/*reused*/"));
    assert!(chunk_content(out.path(), "b.ts").contains("22"));
}

#[test]
fn dispatch_index_fully_rebuilds_from_an_incompatible_out() {
    let src = two_file_src();
    let out = tempdir().unwrap();
    assert_eq!(index_to(out.path(), src.path()), EXIT_SUCCESS);
    plant_sentinel(out.path());

    // Another `content` set makes the persisted index an incompatible seed.
    let code = dispatch(Command::Index {
        path: Some(src.path().to_string_lossy().into_owned()),
        out: Some(out.path().to_string_lossy().into_owned()),
        content: vec![ContentFilter::All],
    });
    assert_eq!(code, EXIT_SUCCESS);

    assert!(!chunk_content(out.path(), "a.ts").contains("/*reused*/"));
}

#[test]
fn dispatch_search_reports_missing_index() {
    // A nonexistent explicit --index path surfaces a load error → failure.
    let missing = tempdir().unwrap();
    let code = dispatch(Command::Search {
        query: "greet".to_string(),
        paths: vec![],
        top_k: Some(1),
        max_snippet_lines: None,
        content: vec![],
        index: Some(
            missing
                .path()
                .join("does-not-exist")
                .to_string_lossy()
                .into_owned(),
        ),
        git_ref: None,
        signals: false,
    });
    assert_eq!(code, EXIT_FAILURE);
}

#[test]
fn dispatch_init_writes_agent_file() {
    // Init writes under the current working dir; run it in a temp cwd so it
    // does not pollute the repo. Serialize cwd mutation with a mutex since
    // tests share the process.
    use std::sync::Mutex;
    static CWD_LOCK: Mutex<()> = Mutex::new(());
    let _guard = CWD_LOCK.lock().unwrap();

    let dir = tempdir().unwrap();
    let original = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let code = dispatch(Command::Init {
        agent: Some(Agent::Claude),
        force: false,
        skill: false,
        global: false,
        pointer: false,
    });
    std::env::set_current_dir(original).unwrap();

    assert_eq!(code, EXIT_SUCCESS);
    assert!(dir.path().join(".claude/agents/csp-search.md").exists());
    // Without --skill, init writes only the sub-agent file.
    assert!(!dir.path().join(".agents").exists());
    assert!(!dir.path().join(".claude/skills").exists());
}

#[test]
fn dispatch_rejects_index_or_ref_with_several_paths() {
    // Both are rejected before anything is loaded or built.
    let paths = || vec!["a".to_string(), "b".to_string()];
    let search = |index: Option<&str>, git_ref: Option<&str>| {
        dispatch(Command::Search {
            query: "greet".to_string(),
            paths: paths(),
            top_k: None,
            max_snippet_lines: None,
            content: vec![],
            index: index.map(str::to_string),
            git_ref: git_ref.map(str::to_string),
            signals: false,
        })
    };
    assert_eq!(search(Some("saved"), None), EXIT_FAILURE);
    assert_eq!(search(None, Some("main")), EXIT_FAILURE);
    let related = dispatch(Command::FindRelated {
        file: "a/x.ts".to_string(),
        line: "1".to_string(),
        paths: paths(),
        top_k: None,
        max_snippet_lines: None,
        content: vec![],
        index: None,
        git_ref: Some("main".to_string()),
        signals: false,
    });
    assert_eq!(related, EXIT_FAILURE);
}

/// Reads a repository file a drift test compares against. `None` when it
/// is absent, as outside the repository (e.g. a crates.io source
/// package); any other read error fails the test.
pub(crate) fn read_repo_file(path: &std::path::Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping: {} not found", path.display());
            None
        }
        Err(e) => panic!("read {}: {e}", path.display()),
    }
}

#[test]
fn read_repo_file_skips_a_missing_file() {
    let dir = tempdir().unwrap();
    assert_eq!(read_repo_file(&dir.path().join("missing.md")), None);
}

#[test]
#[should_panic(expected = "read ")]
fn read_repo_file_fails_on_other_read_errors() {
    let dir = tempdir().unwrap();
    read_repo_file(dir.path());
}

#[test]
fn signals_flag_parses_on_search_and_find_related() {
    use clap::Parser;
    let signals_of = |args: &[&str]| match Cli::try_parse_from(args).unwrap().command {
        Command::Search { signals, .. } | Command::FindRelated { signals, .. } => signals,
        _ => panic!("expected search or find-related"),
    };
    assert!(!signals_of(&["csp", "search", "greet"]));
    assert!(signals_of(&["csp", "search", "greet", "--signals"]));
    assert!(!signals_of(&["csp", "find-related", "a.ts", "1"]));
    assert!(signals_of(&[
        "csp",
        "find-related",
        "a.ts",
        "1",
        "--signals"
    ]));
}
