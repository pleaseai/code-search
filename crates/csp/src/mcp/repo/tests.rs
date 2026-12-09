use super::*;
use crate::mcp::test_support::{Stub, CODE};

#[test]
fn get_index_rejects_unsafe_schemes() {
    let mut cache = IndexCache::with_seam(Stub::new());
    for url in [
        "ssh://git@github.com/o/r.git",
        "git://github.com/o/r.git",
        "file:///tmp/x",
    ] {
        let err = get_index(Some(url), None, None, CODE, &mut cache).unwrap_err();
        assert!(err.contains("Only https://, http://"), "{url}: {err}");
    }
}

#[test]
fn get_index_requires_source() {
    let mut cache = IndexCache::with_seam(Stub::new());
    let err = get_index(None, None, None, CODE, &mut cache).unwrap_err();
    assert!(err.contains("No repo specified"));
}

#[test]
fn get_index_allows_https_and_path() {
    let mut cache = IndexCache::with_seam(Stub::new());
    assert!(get_index(
        Some("https://github.com/o/r.git"),
        None,
        None,
        CODE,
        &mut cache
    )
    .is_ok());
    assert!(get_index(None, Some("/tmp/default"), None, CODE, &mut cache).is_ok());
}
