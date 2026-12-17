//! `csp impact` and `csp neighbors` check their options before they load or
//! build an index (#274).

use std::fs;
use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

/// Every entry under `dir`, so a failure names what was written.
fn entries(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            found.push(path.display().to_string());
            if path.is_dir() {
                stack.push(path);
            }
        }
    }
    found
}

/// Run `csp <args> <repo>` with an empty `HOME`; assert it exits 1 with
/// `message` and leaves `HOME` empty (no index, models or grammars).
fn assert_rejected_on_a_cold_cache(args: &[&str], message: &str) {
    let home = tempdir().unwrap();
    let repo = tempdir().unwrap();
    fs::write(repo.path().join("lib.py"), "def foo():\n    return 1\n").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_csp"))
        .args(args)
        .arg(repo.path())
        // Every cache root csp or its dependencies may honour points into the
        // empty home, so a write anywhere shows up in the check below.
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("XDG_CACHE_HOME", home.path())
        .env("HF_HOME", home.path())
        .env("LOCALAPPDATA", home.path())
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), message);
    assert!(out.stdout.is_empty());
    assert_eq!(entries(home.path()), Vec::<String>::new());
}

#[test]
fn a_bad_depth_on_a_cold_cache_exits_1_and_writes_nothing() {
    assert_rejected_on_a_cold_cache(
        &["impact", "--name", "foo", "--depth", "0"],
        "depth must be between 1 and 10, got 0",
    );
}

#[test]
fn a_zero_neighbors_limit_on_a_cold_cache_exits_1_and_writes_nothing() {
    assert_rejected_on_a_cold_cache(
        &["neighbors", "--name", "foo", "--limit", "0"],
        "limit must be at least 1, got 0",
    );
}
