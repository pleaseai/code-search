use super::*;
use crate::mcp::test_support::{Stub, CODE};

#[test]
fn cache_reuses_second_call() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let first = cache.get("/tmp/repo", None, CODE).unwrap();
    let second = cache.get("/tmp/repo", None, CODE).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(*cache.seam.path_calls.borrow(), 1);
}

#[test]
fn cache_keys_on_content() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let code = cache.get("/tmp/repo", None, CODE).unwrap();
    let docs = cache
        .get("/tmp/repo", None, &[ContentType::Code, ContentType::Docs])
        .unwrap();
    // Same repo, different content → a distinct index, not a cache hit.
    assert!(!Arc::ptr_eq(&code, &docs));
    assert_eq!(cache.size(), 2);
    assert_eq!(*cache.seam.path_calls.borrow(), 2);

    // Order and duplicates don't matter: the key is normalized.
    let again = cache
        .get(
            "/tmp/repo",
            None,
            &[ContentType::Docs, ContentType::Code, ContentType::Docs],
        )
        .unwrap();
    assert!(Arc::ptr_eq(&docs, &again));
    assert_eq!(*cache.seam.path_calls.borrow(), 2);

    // Evicting one content variant leaves the other in place.
    cache.evict("/tmp/repo", None, CODE);
    assert_eq!(cache.size(), 1);
    assert!(Arc::ptr_eq(
        &docs,
        &cache
            .get("/tmp/repo", None, &[ContentType::Code, ContentType::Docs])
            .unwrap()
    ));
}

#[test]
fn cache_evict_forces_rebuild() {
    let mut cache = IndexCache::with_seam(Stub::new());
    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 1);
    cache.evict("/tmp/repo", None, CODE);
    assert_eq!(cache.size(), 0);
    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 2);
}

#[test]
fn cache_lru_evicts_oldest() {
    let mut cache = IndexCache::with_seam(Stub::new());
    for i in 0..10 {
        cache.get(&format!("/tmp/repo-{i}"), None, CODE).unwrap();
    }
    assert_eq!(cache.size(), 10);
    cache.get("/tmp/repo-10", None, CODE).unwrap();
    assert_eq!(cache.size(), 10);
    // repo-0 (oldest) was evicted → re-getting it rebuilds.
    let before = *cache.seam.path_calls.borrow();
    cache.get("/tmp/repo-0", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), before + 1);
}

#[test]
fn cache_git_vs_path_routing() {
    let mut cache = IndexCache::with_seam(Stub::new());
    cache
        .get("https://github.com/org/repo.git", None, CODE)
        .unwrap();
    assert_eq!(*cache.seam.git_calls.borrow(), 1);
    assert_eq!(*cache.seam.path_calls.borrow(), 0);
    cache.get("/tmp/local", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 1);
}

#[test]
fn cache_revalidates_stale_local_path() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let key = cache.compute_key("/tmp/repo", None, CODE);

    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 1);
    assert!(cache.tasks.get(&key).unwrap().revalidate_cooldown >= MIN_REVALIDATE_COOLDOWN);

    // Within the cooldown window the entry is served without a fingerprint
    // check, so it's not rebuilt even if the fingerprint has drifted.
    *cache.seam.fingerprint.borrow_mut() = Some("fp2".to_string());
    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 1);

    // Force the cooldown to have elapsed → the next get revalidates, sees the
    // changed fingerprint, evicts, and rebuilds.
    cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 2);
    assert_eq!(cache.size(), 1);

    // Rebuilt entry captured fp2; past the cooldown with an unchanged
    // fingerprint → revalidated but matches → served, no rebuild, and the
    // next revalidation is deferred by a fresh cooldown window.
    cache.tasks.get_mut(&key).unwrap().revalidate_after = Instant::now();
    cache.get("/tmp/repo", None, CODE).unwrap();
    assert_eq!(*cache.seam.path_calls.borrow(), 2);
    assert!(cache.tasks.get(&key).unwrap().revalidate_after > Instant::now());
}

#[test]
fn cache_git_url_not_revalidated() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let url = "https://github.com/org/repo.git";
    let key = cache.compute_key(url, None, CODE);
    cache.get(url, None, CODE).unwrap();
    assert_eq!(*cache.seam.git_calls.borrow(), 1);

    // Git entries are still revalidated once the cooldown elapses (against the
    // live models and grammars), but a git entry stores `fingerprint: None`, so
    // the fingerprint comparison is skipped: a live fingerprint reported for the
    // URL must not evict it. Force the cooldown to have elapsed so `get` enters
    // the revalidation branch instead of serving the entry untouched.
    *cache.seam.fingerprint.borrow_mut() = Some("fp2".to_string());
    *cache.seam.git_fingerprint.borrow_mut() = Some("fp2".to_string());
    let forced = Instant::now();
    cache.tasks.get_mut(&key).unwrap().revalidate_after = forced;
    cache.get(url, None, CODE).unwrap();
    assert_eq!(*cache.seam.git_calls.borrow(), 1);
    // The revalidation branch ran and kept the entry: its next revalidation
    // was pushed out by a fresh cooldown window.
    assert!(cache.tasks.get(&key).unwrap().revalidate_after > forced);
}

#[test]
fn cache_failure_not_poisoned() {
    let mut seam = Stub::new();
    seam.fail = true;
    let mut cache = IndexCache::with_seam(seam);
    assert!(cache.get("/tmp/will-fail", None, CODE).is_err());
    assert_eq!(cache.size(), 0);
}
