//! `repo` as a string or a list: de-duplication, the empty-list error, and the
//! session cache's memoized merge (semble #263).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use crate::shape::ShapeOptions;

use serde_json::json;

use super::cache::CACHE_MAX_SIZE;
use super::*;
use crate::indexing::dense::{make_stub_model, SelectableBasicBackend};
use crate::indexing::index::{CspIndex, CspIndexState};
use crate::indexing::lexical::LexicalIndex;
use crate::indexing::sparse::Bm25Index;
use crate::types::{Chunk, ContentType};

const CODE: &[ContentType] = &[ContentType::Code];
const API: &str = "/tmp/csp-repo-tests/api";
const WEB: &str = "/tmp/csp-repo-tests/web";

/// One-chunk index whose only file is `lib.rs`, a function named after the repo.
fn repo_index(source: &str) -> CspIndex {
    let name = Path::new(source).file_name().unwrap().to_string_lossy();
    CspIndex::new(CspIndexState {
        model: make_stub_model(4),
        sparse_index: LexicalIndex::Bm25(Bm25Index::build(&[vec![name.to_string()]])),
        sparse_model_id: None,
        semantic_index: SelectableBasicBackend::from_vectors(vec![vec![1.0, 0.0, 0.0, 0.0]])
            .unwrap(),
        chunks: vec![Chunk {
            content: format!("fn {name}() {{}}"),
            file_path: "lib.rs".to_string(),
            start_line: 1,
            end_line: 10,
            language: Some("rust".to_string()),
            definitions: None,
        }],
        model_path: "test".to_string(),
        root: None,
        content: vec![ContentType::Code],
        files: Default::default(),
        graph: Default::default(),
    })
}

/// Builds [`repo_index`] per source, counting builds; each source's
/// fingerprint can be changed to fake an edit in that repo.
#[derive(Default)]
struct PerRepo {
    builds: RefCell<HashMap<String, usize>>,
    fingerprints: RefCell<HashMap<String, String>>,
    /// Every build's (source, git ref), in call order.
    loads: RefCell<Vec<(String, Option<String>)>>,
}

impl PerRepo {
    fn builds(&self, source: &str) -> usize {
        self.builds.borrow().get(source).copied().unwrap_or(0)
    }
}

impl LoadOrBuild for PerRepo {
    fn load_or_build(
        &self,
        source: &str,
        _c: &[ContentType],
        git_ref: Option<&str>,
    ) -> Result<CspIndex, String> {
        self.loads
            .borrow_mut()
            .push((source.to_string(), git_ref.map(str::to_string)));
        *self
            .builds
            .borrow_mut()
            .entry(source.to_string())
            .or_default() += 1;
        Ok(repo_index(source))
    }

    fn fingerprint(&self, source: &str, _c: &[ContentType]) -> Option<String> {
        Some(
            self.fingerprints
                .borrow()
                .get(source)
                .cloned()
                .unwrap_or_default(),
        )
    }
}

fn many(repos: &[&str]) -> RepoSelection {
    RepoSelection::Many(repos.iter().map(|r| r.to_string()).collect())
}

fn search(cache: &mut IndexCache<PerRepo>, repo: &RepoSelection) -> serde_json::Value {
    let out = search_tool(
        cache,
        None,
        None,
        "fn",
        Some(repo),
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    serde_json::from_str(&out).unwrap_or_else(|_| json!({ "message": out }))
}

#[test]
fn repo_list_searches_the_repos_together() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let out = search(&mut cache, &many(&[WEB, API]));

    let mut paths: Vec<&str> = out["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["file_path"].as_str().unwrap())
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, ["api/lib.rs", "web/lib.rs"]);
    assert_eq!(out["repos"], json!({ "api": API, "web": WEB }));
}

#[test]
fn repo_string_and_single_entry_list_have_no_repos_key() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    for repo in [RepoSelection::from(API), many(&[API]), many(&[API, API])] {
        let out = search(&mut cache, &repo);
        assert_eq!(out["results"][0]["file_path"], "lib.rs", "{repo:?}");
        assert!(out.get("repos").is_none(), "{repo:?}");
    }
    // Every spelling resolved to the one cached entry.
    assert_eq!(cache.seam.builds(API), 1);
}

#[test]
fn repo_list_duplicates_collapse_in_order() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let out = search(&mut cache, &many(&[API, WEB, API]));
    assert_eq!(out["repos"], json!({ "api": API, "web": WEB }));
    assert_eq!(cache.seam.builds(API), 1);
}

#[test]
fn repo_list_collapses_spellings_of_one_repo() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let trailing = format!("{API}/");
    let dotted = "/tmp/csp-repo-tests/./web/../api";
    let out = search(&mut cache, &many(&[&trailing, API, dotted, WEB]));
    assert_eq!(out["repos"], json!({ "api": API, "web": WEB }), "{out}");
    // Loaded once, under the first spelling the caller gave.
    assert_eq!(cache.seam.builds(&trailing), 1);
    assert_eq!(cache.seam.builds(API), 0);
}

#[cfg(unix)]
#[test]
fn repo_list_keeps_two_repos_a_symlinked_parent_tells_apart() {
    // `ws/link/../api` is `ext/api`, not `ws/api`: lexical folding would drop
    // one of these two repos from the list.
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["ws/api", "ext/proj", "ext/api"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    std::os::unix::fs::symlink(tmp.path().join("ext/proj"), tmp.path().join("ws/link")).unwrap();
    let local = tmp.path().join("ws/api").to_string_lossy().into_owned();
    let through_link = tmp
        .path()
        .join("ws/link/../api")
        .to_string_lossy()
        .into_owned();
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let merged = get_repo_index(
        Some(&many(&[&local, &through_link])),
        None,
        None,
        CODE,
        &mut cache,
    )
    .unwrap();
    assert_eq!(merged.sources.len(), 2);
    // Each part is its own session entry (#204): before the session key
    // resolved symlinks, `through_link` was served `local`'s cached index.
    assert_eq!(cache.seam.builds(&local), 1);
    assert_eq!(cache.seam.builds(&through_link), 1);
}

#[cfg(unix)]
#[test]
fn session_key_resolves_a_symlink_before_dotdot() {
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["work/x", "elsewhere/dir", "elsewhere/x"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    let link = tmp.path().join("work/link");
    std::os::unix::fs::symlink(tmp.path().join("elsewhere/dir"), &link).unwrap();
    let path = |p: &str| tmp.path().join(p).to_string_lossy().into_owned();
    let cache = IndexCache::with_seam(PerRepo::default());
    let key = |source: &str| cache.compute_key(source, None, CODE);

    assert_ne!(key(&path("work/link/../x")), key(&path("work/x")));
    assert_eq!(key(&path("work/link/../x")), key(&path("elsewhere/x")));
    assert_eq!(key(&path("work/link")), key(&path("elsewhere/dir/")));
}

/// #205: spellings of one git URL are cloned and indexed once, under the
/// first spelling; a URL differing in path case is another repo.
#[test]
fn repo_list_collapses_spellings_of_one_git_url() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let spellings = [
        "https://host/o/r.git",
        "https://host/o/r",
        "https://host/o/r/",
        "https://HOST/o/r",
        "https://host/o/R",
    ];
    let out = search(&mut cache, &many(&spellings));
    assert_eq!(
        out["repos"],
        json!({ "r": "https://host/o/r.git", "R": "https://host/o/R" }),
        "{out}"
    );
    assert_eq!(cache.seam.builds("https://host/o/r.git"), 1);
    assert_eq!(cache.seam.builds("https://host/o/R"), 1);
    for later in &spellings[1..4] {
        assert_eq!(cache.seam.builds(later), 0, "{later}");
    }
    // A single repo spelled another way is the same session entry.
    search(&mut cache, &RepoSelection::from("https://HOST/o/r/"));
    assert_eq!(cache.seam.builds("https://HOST/o/r/"), 0);
    // Each ref is still its own entry.
    assert_ne!(
        cache.compute_key("https://host/o/r.git", Some("main"), CODE),
        cache.compute_key("https://host/o/r", None, CODE)
    );
    assert_eq!(
        cache.compute_key("https://host/o/r.git", Some("main"), CODE),
        cache.compute_key("https://host/o/r", Some("main"), CODE)
    );
}

/// A URL at a ref and another URL that ends in `@ref` are two entries.
#[test]
fn session_key_keeps_the_ref_apart_from_the_url() {
    let cache = IndexCache::with_seam(PerRepo::default());
    assert_ne!(
        cache.compute_key("https://host/o/r.git", Some("main"), CODE),
        cache.compute_key("https://host/o/r@main", None, CODE)
    );
}

/// Two spellings of one URL share a session entry, but a reused merge must
/// not list the earlier call's spelling.
#[test]
fn merged_index_lists_the_spellings_of_the_current_call() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let first = search(
        &mut cache,
        &many(&["https://host/o/r.git", "https://host/o/s"]),
    );
    assert_eq!(first["repos"]["r"], "https://host/o/r.git");
    let second = search(&mut cache, &many(&["https://host/o/r", "https://host/o/s"]));
    assert_eq!(second["repos"]["r"], "https://host/o/r", "{second}");
    // Still one build per repo: only the merge was redone.
    assert_eq!(cache.seam.builds("https://host/o/r.git"), 1);
    assert_eq!(cache.seam.builds("https://host/o/r"), 0);
}

#[test]
fn a_list_longer_than_the_cache_is_not_memoized() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let sources: Vec<String> = (0..=CACHE_MAX_SIZE)
        .map(|i| format!("/tmp/csp-repo-tests/r{i}"))
        .collect();
    let repos = RepoSelection::Many(sources.clone());
    let merged = get_repo_index(Some(&repos), None, None, CODE, &mut cache).unwrap();
    // Every repo is searched, but the first part was evicted while the last
    // loaded, so the merge is not kept (it would pin that evicted index).
    assert_eq!(merged.sources.len(), sources.len());
    assert!(cache.merged.is_none());
}

#[test]
fn empty_repo_list_and_empty_entry_are_errors() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let out = search(&mut cache, &many(&[]));
    assert_eq!(
        out["message"],
        "`repo` must name at least one local path or git URL."
    );
    let out = search(&mut cache, &many(&[API, ""]));
    assert!(out["message"]
        .as_str()
        .unwrap()
        .contains("must be non-empty"));
    assert_eq!(cache.size(), 0);
}

#[test]
fn empty_repo_string_falls_back_to_the_default_source_and_ref() {
    // #206: `repo: ""` resolves exactly like an omitted `repo`.
    for repo in [None, Some(RepoSelection::from(""))] {
        let mut cache = IndexCache::with_seam(PerRepo::default());
        let index = get_repo_index(repo.as_ref(), Some(API), Some("v1"), CODE, &mut cache);
        assert!(index.is_ok(), "{repo:?}: {:?}", index.err());
        assert_eq!(
            *cache.seam.loads.borrow(),
            [(API.to_string(), Some("v1".to_string()))],
            "{repo:?}"
        );
    }
}

#[test]
fn empty_repo_string_without_a_default_is_an_error() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let err =
        get_repo_index(Some(&RepoSelection::from("")), None, None, CODE, &mut cache).unwrap_err();
    assert!(err.contains("No repo specified"), "{err}");
}

#[test]
fn empty_list_entry_is_an_error_even_with_a_default() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let err =
        get_repo_index(Some(&many(&[API, ""])), Some(WEB), None, CODE, &mut cache).unwrap_err();
    assert!(err.contains("must be non-empty"), "{err}");
    assert!(cache.seam.loads.borrow().is_empty());
}

#[test]
fn repo_list_rejects_unsafe_scheme_entries() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let out = search(&mut cache, &many(&[API, "ssh://git@github.com/o/r.git"]));
    assert!(out["message"]
        .as_str()
        .unwrap()
        .contains("Only https://, http://"));
}

#[test]
fn merged_index_is_memoized_until_a_part_changes() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let repos = many(&[API, WEB]);
    let first = get_repo_index(Some(&repos), None, None, CODE, &mut cache).unwrap();
    let again = get_repo_index(Some(&repos), None, None, CODE, &mut cache).unwrap();
    assert!(Arc::ptr_eq(&first, &again), "merge was redone");

    // Edit `web` and let its cooldown lapse: the part is rebuilt, so the
    // memoized merge must not be served.
    cache
        .seam
        .fingerprints
        .borrow_mut()
        .insert(WEB.to_string(), "edited".to_string());
    let key = cache.compute_key(WEB, None, CODE);
    cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
    let rebuilt = get_repo_index(Some(&repos), None, None, CODE, &mut cache).unwrap();
    assert_eq!(cache.seam.builds(WEB), 2);
    assert!(!Arc::ptr_eq(&first, &rebuilt), "stale merge served");
}

#[test]
fn evicting_a_part_drops_the_memoized_merge() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    get_repo_index(Some(&many(&[API, WEB])), None, None, CODE, &mut cache).unwrap();
    assert!(cache.merged.is_some());

    // An unrelated eviction keeps it; evicting a part drops it, so the merge
    // no longer holds the evicted index alive.
    cache.evict("/tmp/csp-repo-tests/other", None, CODE);
    assert!(cache.merged.is_some());
    cache.evict(API, None, CODE);
    assert!(cache.merged.is_none());
}

#[test]
fn find_related_accepts_a_prefixed_path_on_a_merged_index() {
    let mut cache = IndexCache::with_seam(PerRepo::default());
    let repos = many(&[API, WEB]);
    let out = find_related_tool(
        &mut cache,
        None,
        None,
        "web/lib.rs",
        1,
        Some(&repos),
        CODE,
        5,
        &ShapeOptions::default(),
        None,
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["query"], "Chunks related to web/lib.rs:1");
    assert_eq!(value["results"][0]["file_path"], "api/lib.rs");
    assert_eq!(value["repos"], json!({ "api": API, "web": WEB }));
}
