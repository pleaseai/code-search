use std::cell::RefCell;

use super::*;
use crate::indexing::types::FileManifestEntry;

fn entry(missing_grammar: Option<&str>) -> FileManifestEntry {
    FileManifestEntry {
        hash: "h".to_string(),
        start: 0,
        count: 0,
        missing_grammar: missing_grammar.map(str::to_string),
        chars: None,
    }
}

#[test]
fn language_pack_version_matches_the_lockfile() {
    let lock =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.lock")).unwrap();
    let package = lock
        .split("[[package]]")
        .find(|block| block.contains("name = \"tree-sitter-language-pack\""))
        .expect("tree-sitter-language-pack is locked");
    assert!(
        package.contains(&format!("version = \"{LANGUAGE_PACK_VERSION}\"")),
        "bump LANGUAGE_PACK_VERSION to the locked version: {package}"
    );
}

#[test]
fn chunker_fingerprint_is_a_stable_sha256() {
    let fingerprint = chunker_fingerprint();
    assert_eq!(fingerprint.len(), 64);
    assert!(fingerprint.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(fingerprint, chunker_fingerprint());
}

#[test]
fn files_to_rechunk_checks_each_language_once() {
    let files: FileManifest = [
        ("a.ts", entry(Some("typescript"))),
        ("b.ts", entry(Some("typescript"))),
        ("c.fs", entry(Some("fsharp"))),
        ("d.ts", entry(None)),
    ]
    .into_iter()
    .map(|(path, entry)| (path.to_string(), entry))
    .collect();
    let calls = RefCell::new(Vec::new());
    let available = |language: &str| {
        calls.borrow_mut().push(language.to_string());
        language == "typescript"
    };

    let rechunk = files_to_rechunk(&files, &available);

    let expected: HashSet<String> = ["a.ts", "b.ts"].map(String::from).into();
    assert_eq!(rechunk, expected);
    let mut calls = calls.into_inner();
    calls.sort();
    assert_eq!(calls, ["fsharp", "typescript"]);
}

#[test]
fn an_unknown_grammar_is_not_available_offline() {
    assert!(!grammar_available_offline(
        "__definitely_not_a_real_language__"
    ));
}
