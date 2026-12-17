//! `csp impact` checks its options before it loads or builds an index (#274).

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

#[test]
fn a_bad_depth_on_a_cold_cache_exits_1_and_writes_nothing() {
    let home = tempdir().unwrap();
    let repo = tempdir().unwrap();
    fs::write(repo.path().join("lib.py"), "def foo():\n    return 1\n").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_csp"))
        .args(["impact", "--name", "foo", "--depth", "0"])
        .arg(repo.path())
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "depth must be between 1 and 10, got 0"
    );
    assert!(out.stdout.is_empty());
    assert_eq!(entries(home.path()), Vec::<String>::new());
}
