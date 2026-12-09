//! `CspIndex::merge` — multi-repo search (upstream #263, `tests/index/test_index.py`).

use super::*;
use crate::indexing::source::source_key;
use crate::indexing::sparse_index::tests::identity_model;
use crate::utils::resolve_chunk;

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    for (name, body) in files {
        std::fs::write(dir.path().join(name), body).unwrap();
    }
    dir
}

fn source(dir: &tempfile::TempDir) -> String {
    source_key(&dir.path().to_string_lossy())
}

fn label(dir: &tempfile::TempDir) -> String {
    let source = source(dir);
    Path::new(&source)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// Two real repos built with `retriever`, merged: `(main, side, merged)`.
fn merged_repos(retriever: Retriever) -> (tempfile::TempDir, tempfile::TempDir, CspIndex) {
    let main = repo(&[
        (
            "auth.ts",
            "export function login(password: string) {\n  return checkPassword(password)\n}\n",
        ),
        ("utils.ts", "export const retries = 3\n"),
    ]);
    let side = repo(&[(
        "client.ts",
        "export function callLogin(password: string) {\n  return post('/login', password)\n}\n",
    )]);
    let build = |dir: &tempfile::TempDir| {
        let index = CspIndex::from_path_with_retriever(
            dir.path(),
            &LoadOptions::default(),
            None,
            retriever.clone(),
        )
        .unwrap();
        (dir.path().to_string_lossy().into_owned(), index)
    };
    // Passed side-first: labels and order follow the sorted sources instead.
    let merged = CspIndex::merge(vec![build(&side), build(&main)]).unwrap();
    (main, side, merged)
}

#[test]
fn merge_prefixes_paths_records_sources_and_searches_both_repos() {
    let (main, side, merged) = merged_repos(Retriever::Bm25);
    let (m, s) = (label(&main), label(&side));

    // In sorted source order, whatever the argument order.
    let mut expected = vec![(m.clone(), source(&main)), (s.clone(), source(&side))];
    expected.sort_by(|a, b| a.1.cmp(&b.1));
    let actual: Vec<(String, String)> = merged.sources.clone().into_iter().collect();
    assert_eq!(actual, expected);
    let paths: HashSet<&str> = merged.chunks.iter().map(|c| c.file_path.as_str()).collect();
    assert_eq!(
        paths,
        HashSet::from([
            format!("{m}/auth.ts").as_str(),
            format!("{m}/utils.ts").as_str(),
            format!("{s}/client.ts").as_str()
        ])
    );
    assert!(merged.root.is_none());

    let hits: HashSet<String> = merged
        .search(
            "login password",
            &QueryOptions {
                top_k: Some(5),
                ..Default::default()
            },
        )
        .into_iter()
        .map(|r| r.chunk.file_path)
        .collect();
    assert!(hits.contains(&format!("{m}/auth.ts")), "{hits:?}");
    assert!(hits.contains(&format!("{s}/client.ts")), "{hits:?}");

    // find_related takes the prefixed path and ranks across repos.
    let seed = resolve_chunk(&merged.chunks, &format!("{s}/client.ts"), 1).unwrap();
    let related = merged.find_related(
        seed,
        &QueryOptions {
            top_k: Some(5),
            ..Default::default()
        },
    );
    assert!(!related.is_empty());
    assert!(related
        .iter()
        .all(|r| r.chunk.file_path.starts_with(&format!("{m}/"))));
}

#[test]
fn merge_keeps_manifest_and_file_sizes_aligned_with_prefixed_paths() {
    let (main, side, merged) = merged_repos(Retriever::Bm25);
    let (m, s) = (label(&main), label(&side));

    validate_layout(
        &merged.chunks,
        &merged.files,
        merged.sparse_index.doc_order(),
    )
    .unwrap();
    assert!(merged.files.contains_key(&format!("{s}/client.ts")));
    assert_eq!(merged.sparse_index.num_docs(), merged.chunks.len());
    assert_eq!(merged.semantic_index.vectors.len(), merged.chunks.len());

    assert!(merged.file_sizes.is_available());
    assert_eq!(merged.file_sizes.get(&format!("{m}/utils.ts")), Some(25));
    assert!(merged.file_sizes.get(&format!("{s}/client.ts")).is_some());
    assert_eq!(merged.file_sizes.get("utils.ts"), None);
}

#[test]
fn merge_shimmer_indexes_into_one_corpus() {
    let model_id = "csp-test/identity-merge";
    let (main, side, merged) = merged_repos(Retriever::Shimmer {
        model: identity_model(),
        model_id: model_id.to_string(),
    });
    assert_eq!(
        merged.sparse_index.kind(),
        crate::indexing::lexical::SHIMMER
    );
    assert_eq!(merged.sparse_model_id.as_deref(), Some(model_id));
    validate_layout(
        &merged.chunks,
        &merged.files,
        merged.sparse_index.doc_order(),
    )
    .unwrap();

    let hits: HashSet<String> = merged
        .search(
            "login password",
            &QueryOptions {
                top_k: Some(5),
                ..Default::default()
            },
        )
        .into_iter()
        .map(|r| r.chunk.file_path)
        .collect();
    assert!(
        hits.contains(&format!("{}/auth.ts", label(&main))),
        "{hits:?}"
    );
    assert!(
        hits.contains(&format!("{}/client.ts", label(&side))),
        "{hits:?}"
    );
}

fn fixture() -> CspIndex {
    build_index(vec![make_chunk("a.ts", 1, 2, Some("typescript"), "x")])
}

#[test]
fn merge_labels_follow_sorted_sources() {
    // Port of upstream `test_merge_labels`: labels are the repo name in sorted
    // source order, so they don't depend on argument order; repeats get -N.
    let url = "https://github.com/org/repo.git";
    let local = |p: &str| {
        let path = std::path::absolute(p).unwrap();
        path.to_string_lossy().into_owned()
    };
    let (a, b, c, d, e) = (
        local("/a/repo"),
        local("/b/repo"),
        local("/c/repo-2"),
        local("/d/repo"),
        local("/e/other"),
    );
    let sources = [
        url.to_string(),
        d.clone(),
        c.clone(),
        e.clone(),
        a.clone(),
        b.clone(),
    ];
    let merge = |order: Vec<String>| {
        CspIndex::merge(order.into_iter().map(|s| (s, fixture())).collect()).unwrap()
    };
    let merged = merge(sources.to_vec());
    let expected: Vec<(String, String)> = [
        ("repo", a),
        ("repo-2", b),
        ("repo-2-2", c),
        ("repo-3", d),
        ("other", e),
        ("repo-4", url.to_string()),
    ]
    .into_iter()
    .map(|(label, source)| (label.to_string(), source))
    .collect();
    let actual: Vec<(String, String)> = merged.sources.clone().into_iter().collect();
    assert_eq!(actual, expected);
    assert_eq!(merged.chunks[0].file_path, "repo/a.ts");
    assert_eq!(merged.sparse_index.doc_order()[0], "repo/0");

    let reversed = merge(sources.iter().rev().cloned().collect());
    assert_eq!(reversed.sources, merged.sources);
    assert_eq!(reversed.chunks, merged.chunks);
}

#[test]
fn merge_rejects_invalid_parts() {
    let err = |parts: Vec<(&str, CspIndex)>| {
        CspIndex::merge(parts.into_iter().map(|(s, i)| (s.to_string(), i)).collect()).unwrap_err()
    };

    assert!(err(vec![]).contains("No indexes"));

    let mut other_model = fixture();
    other_model.model_path = "/other/model".to_string();
    assert!(err(vec![("/x/a", fixture()), ("/x/b", other_model)]).contains("same model"));

    let mut other_dim = fixture();
    other_dim.model = make_stub_model(8);
    assert!(err(vec![("/x/a", fixture()), ("/x/b", other_dim)]).contains("same model"));

    let mut shimmer = build_index(vec![]);
    shimmer.sparse_index = Retriever::Shimmer {
        model: identity_model(),
        model_id: "csp-test/identity".to_string(),
    }
    .empty_index();
    shimmer.sparse_model_id = Some("csp-test/identity".to_string());
    assert!(err(vec![("/x/a", fixture()), ("/x/b", shimmer)]).contains("same sparse retriever"));

    assert!(err(vec![("/x/a", fixture()), ("/x/a/../a", fixture())]).contains("more than once"));
}

/// #205: spellings of one git URL are one repo; a path differing in case is
/// another, listed under the URL as the caller wrote it.
#[test]
fn merge_keys_git_urls_by_their_canonical_form() {
    let parts = |urls: [&str; 2]| -> Vec<(String, CspIndex)> {
        urls.iter().map(|u| (u.to_string(), fixture())).collect()
    };
    for twin in [
        "https://host/o/r/",
        "https://host/o/r.git",
        "https://HOST/o/r",
    ] {
        let err = CspIndex::merge(parts(["https://host/o/r", twin])).unwrap_err();
        assert!(err.contains("more than once"), "{twin}: {err}");
    }
    let merged = CspIndex::merge(parts(["https://host/o/r.git", "https://host/o/R"])).unwrap();
    let sources: Vec<(&str, &str)> = merged
        .sources
        .iter()
        .map(|(label, source)| (label.as_str(), source.as_str()))
        .collect();
    assert_eq!(
        sources,
        [("R", "https://host/o/R"), ("r", "https://host/o/r.git")]
    );
}

#[test]
fn save_rejects_merged_index() {
    let merged = CspIndex::merge(vec![("/x/a".to_string(), fixture())]).unwrap();
    let dir = tempdir().unwrap();
    let err = merged.save(dir.path(), None).unwrap_err();
    assert!(err.contains("merged index cannot be saved"), "{err}");
    assert!(!dir.path().join("manifest.json").exists());
}
