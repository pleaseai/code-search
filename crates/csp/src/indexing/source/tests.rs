use std::path::Path;

use tempfile::tempdir;

use super::*;
use crate::indexing::cache::{resolve_cache_dir, CacheLocation};
use crate::types::ContentType;

fn disk_key(source: &str) -> std::path::PathBuf {
    disk_key_at(source, None)
}

fn disk_key_at(source: &str, git_ref: Option<&str>) -> std::path::PathBuf {
    let loc = CacheLocation {
        base_dir: Some("/h/.csp".into()),
        git_ref: git_ref.map(str::to_string),
    };
    resolve_cache_dir(source, &[ContentType::Code], &loc)
}

fn s(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn keeps_urls_verbatim() {
    for url in [
        "https://github.com/org/repo",
        "s3://bucket/repo",
        "git@host:org/repo",
        "deploy@host:org/repo",
        "user@host:repo",
        "file:///srv/git/r.git",
    ] {
        assert_eq!(source_key(url), url);
    }
    // `user@host:/abs` is not scp syntax; it is a local path and gets keyed as one.
    let local = source_key("user@host:/abs");
    assert_ne!(local, "user@host:/abs");
    assert!(Path::new(&local).is_absolute());
}

#[test]
fn resolves_local_paths() {
    let dir = tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let dotted = dir.path().join("sub").join("..");
    let resolved = source_key(&s(&dotted));
    assert_eq!(resolved, source_key(&s(dir.path())));
    assert!(!resolved.starts_with(r"\\?\"), "{resolved}");
}

/// #204: `work/link/../x` names `elsewhere/x`, so it must not share a key with
/// the different folder `work/x` that lexical folding would give.
#[cfg(unix)]
#[test]
fn a_symlink_before_dotdot_is_resolved_before_folding() {
    let tmp = tempdir().unwrap();
    for dir in ["work/x", "elsewhere/dir", "elsewhere/x"] {
        std::fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    std::os::unix::fs::symlink(
        tmp.path().join("elsewhere/dir"),
        tmp.path().join("work/link"),
    )
    .unwrap();
    let through_link = s(&tmp.path().join("work/link/../x"));
    let sibling = s(&tmp.path().join("work/x"));

    assert_ne!(source_key(&through_link), source_key(&sibling));
    assert_ne!(disk_key(&through_link), disk_key(&sibling));
    // It is the folder it actually names.
    assert_eq!(
        disk_key(&through_link),
        disk_key(&s(&tmp.path().join("elsewhere/x")))
    );
}

#[cfg(unix)]
#[test]
fn spellings_of_one_folder_share_a_key() {
    let tmp = tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("r")).unwrap();
    std::os::unix::fs::symlink(tmp.path().join("r"), tmp.path().join("alias")).unwrap();
    let real = disk_key(&s(&tmp.path().join("r")));
    for spelling in [
        s(&tmp.path().join("alias")),
        s(&tmp.path().join(".").join("r")),
        format!("{}/", s(&tmp.path().join("r"))),
    ] {
        assert_eq!(disk_key(&spelling), real, "{spelling}");
    }
}

#[test]
fn a_missing_path_keys_deterministically() {
    let tmp = tempdir().unwrap();
    let missing = tmp.path().join("not-yet");
    let folded = s(&tmp.path().join("a").join("..").join("not-yet"));
    assert_eq!(source_key(&s(&missing)), source_key(&s(&missing)));
    assert_eq!(source_key(&folded), source_key(&s(&missing)));
    assert_eq!(disk_key(&folded), disk_key(&s(&missing)));
}

/// #205: one canonical form per git URL — scheme and host lower-cased, a
/// trailing `/` and `.git` dropped, the path's case kept.
#[test]
fn git_url_spellings_share_a_key() {
    let canonical = "https://host/o/r";
    for spelling in [
        "https://host/o/r",
        "https://host/o/r/",
        "https://host/o/r.git",
        "https://host/o/r.git/",
        "https://HOST/o/r",
    ] {
        assert_eq!(source_key(spelling), canonical, "{spelling}");
        assert_eq!(disk_key(spelling), disk_key(canonical), "{spelling}");
    }
    // Only the host is lower-cased: the user and the path keep their case.
    assert_eq!(
        source_key("ssh://Git@Example.COM:22/O/R.git"),
        "ssh://Git@example.com:22/O/R"
    );
    assert_ne!(source_key("https://host/o/R"), canonical);
    // A ref still keys its own entry.
    assert_ne!(
        disk_key_at("https://host/o/r.git", Some("main")),
        disk_key_at("https://host/o/r", None)
    );
    assert_eq!(
        disk_key_at("https://host/o/r.git", Some("main")),
        disk_key_at("https://HOST/o/r/", Some("main"))
    );
}

/// scp-style remotes are canonicalized among themselves but never mapped onto
/// an `ssh://` or `https://` spelling.
#[test]
fn scp_remotes_stay_apart_from_scheme_urls() {
    assert_eq!(source_key("git@GitHub.com:o/r.git"), "git@github.com:o/r");
    assert_eq!(source_key("git@github.com:o/r/"), "git@github.com:o/r");
    assert_ne!(
        source_key("git@github.com:o/r.git"),
        source_key("https://github.com/o/r.git")
    );
    // `.git` alone is a segment, not a suffix to drop.
    assert_eq!(source_key("https://host/.git"), "https://host/.git");
}

#[test]
fn dedup_keeps_the_first_spelling_of_each_source() {
    let tmp = tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("r")).unwrap();
    let r = s(&tmp.path().join("r"));
    let list = [
        "https://host/o/r.git".to_string(),
        format!("{r}/"),
        "https://HOST/o/r/".to_string(),
        "https://host/o/R".to_string(),
        r.clone(),
        "https://host/o/r".to_string(),
    ];
    assert_eq!(
        dedup_sources(&list),
        ["https://host/o/r.git", &format!("{r}/"), "https://host/o/R"]
    );
}

/// The loader opens `~/r` as written (`./~/r`), so the key must name that
/// folder, never `$HOME/r`.
#[test]
fn tilde_is_not_expanded() {
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(source_key("~/r"), s(&cwd.join("~").join("r")));
    assert_eq!(source_key("~"), s(&cwd.join("~")));
}
