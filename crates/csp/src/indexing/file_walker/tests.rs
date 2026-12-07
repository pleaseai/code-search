use super::*;
use std::fs;
use tempfile::tempdir;

fn rel_sorted(root: &Path, paths: &[PathBuf]) -> Vec<String> {
    let mut out: Vec<String> = paths
        .iter()
        .map(|p| {
            p.strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace(std::path::MAIN_SEPARATOR, "/")
        })
        .collect();
    out.sort();
    out
}

#[test]
fn default_ignored_dirs_uses_csp_not_semble() {
    assert!(DEFAULT_IGNORED_DIRS.contains(&".csp/"));
    assert!(!DEFAULT_IGNORED_DIRS.contains(&".semble/"));
    for d in [
        ".git/",
        "node_modules/",
        "dist/",
        "build/",
        ".next/",
        "__pycache__/",
    ] {
        assert!(DEFAULT_IGNORED_DIRS.contains(&d));
    }
}

#[test]
fn yields_ts_files_recursively() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.ts"), "a").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/b.ts"), "b").unwrap();
    fs::write(root.join("sub/c.md"), "c").unwrap();
    fs::create_dir(root.join("sub/nested")).unwrap();
    fs::write(root.join("sub/nested/d.ts"), "d").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(
        rel_sorted(root, &results),
        ["a.ts", "sub/b.ts", "sub/nested/d.ts"]
    );
}

#[test]
fn always_ignores_git_and_node_modules() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("keep.ts"), "k").unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(root.join(".git/hidden.ts"), "h").unwrap();
    fs::create_dir(root.join("node_modules")).unwrap();
    fs::write(root.join("node_modules/pkg.ts"), "p").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["keep.ts"]);
}

#[test]
fn gitignore_excludes_matching_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".gitignore"), "*.log\n").unwrap();
    fs::write(root.join("foo.log"), "foo").unwrap();
    fs::write(root.join("bar.txt"), "bar").unwrap();

    let results = walk_files(root, &[".log", ".txt"], &[]);
    assert_eq!(rel_sorted(root, &results), ["bar.txt"]);
}

#[test]
fn negation_with_extension_bypasses_extension_filter() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".gitignore"), "*.log\n!special.log\n").unwrap();
    fs::write(root.join("foo.log"), "foo").unwrap();
    fs::write(root.join("special.log"), "special").unwrap();
    fs::write(root.join("keep.ts"), "k").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["keep.ts", "special.log"]);
}

#[test]
fn cspignore_honoured_alongside_gitignore() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".gitignore"), "gitignored.ts\n").unwrap();
    fs::write(root.join(".cspignore"), "cspignored.ts\n").unwrap();
    fs::write(root.join("keep.ts"), "k").unwrap();
    fs::write(root.join("gitignored.ts"), "g").unwrap();
    fs::write(root.join("cspignored.ts"), "c").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["keep.ts"]);
}

#[test]
fn respects_nested_gitignore() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("top.ts"), "t").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("sub/.gitignore"), "skip.ts\n").unwrap();
    fs::write(root.join("sub/skip.ts"), "s").unwrap();
    fs::write(root.join("sub/keep.ts"), "k").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["sub/keep.ts", "top.ts"]);
}

#[test]
fn honours_extra_ignore_arg() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("foo.ts"), "f").unwrap();
    fs::write(root.join("bar.ts"), "b").unwrap();

    let results = walk_files(root, &[".ts"], &["foo.ts"]);
    assert_eq!(rel_sorted(root, &results), ["bar.ts"]);
}

#[test]
fn filters_by_extension_case_insensitive() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("a.TS"), "a").unwrap();
    fs::write(root.join("b.ts"), "b").unwrap();
    fs::write(root.join("c.md"), "c").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["a.TS", "b.ts"]);
}

// --- load_ignore_for_dir / is_ignored ---

#[test]
fn load_returns_none_without_ignore_files() {
    let dir = tempdir().unwrap();
    assert!(load_ignore_for_dir(dir.path()).is_none());
}

#[test]
fn load_combines_gitignore_and_cspignore() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "a.ts\n").unwrap();
    fs::write(dir.path().join(".cspignore"), "b.ts\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    let pats: Vec<&str> = spec.patterns.iter().map(|p| p.pattern.as_str()).collect();
    assert_eq!(pats, ["a.ts", "b.ts"]);
}

#[test]
fn load_skips_blanks_and_comments() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "# comment\n\n*.log\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    assert_eq!(spec.patterns.len(), 1);
    assert_eq!(spec.patterns[0].pattern, "*.log");
}

#[test]
fn is_ignored_found_for_negation_with_extension() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "*.log\n!special.log\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    let check = is_ignored(&dir.path().join("special.log"), false, &[&spec]);
    assert!(!check.ignored);
    assert!(check.found);
    assert!(spec.has_negated_ext_pattern);
}

#[test]
fn is_ignored_no_found_for_negation_without_extension() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "vendor/\n!vendor/keep/\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    let check = is_ignored(&dir.path().join("vendor/keep"), true, &[&spec]);
    assert!(!check.found);
    assert!(!spec.has_negated_ext_pattern);
}

#[test]
fn is_ignored_true_when_pattern_matches() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    let check = is_ignored(&dir.path().join("foo.log"), false, &[&spec]);
    assert!(check.ignored);
}

#[test]
fn has_negated_ext_pattern_false_without_negations() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(".gitignore"), "*.log\n*.tmp\n").unwrap();
    let spec = load_ignore_for_dir(dir.path()).unwrap();
    assert!(!spec.has_negated_ext_pattern);
}

#[test]
fn preserves_outer_ignored_state_across_specs() {
    let outer = tempdir().unwrap();
    fs::write(outer.path().join(".gitignore"), "*.log\n").unwrap();
    let outer_spec = load_ignore_for_dir(outer.path()).unwrap();

    let sub = outer.path().join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join(".gitignore"), "*.tmp\n").unwrap();
    let inner_spec = load_ignore_for_dir(&sub).unwrap();

    let check = is_ignored(&sub.join("foo.log"), false, &[&outer_spec, &inner_spec]);
    assert!(check.ignored);
}

#[test]
fn git_info_exclude_skips_matching_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "# local\nsecret.ts\n").unwrap();
    fs::write(root.join("a.ts"), "a").unwrap();
    fs::write(root.join("secret.ts"), "s").unwrap();

    let results = walk_files(root, &[".ts"], &[]);
    assert_eq!(rel_sorted(root, &results), ["a.ts"]);
}

#[test]
fn git_info_exclude_followed_from_linked_worktree() {
    let dir = tempdir().unwrap();
    let main = dir.path().join("main");
    let gitdir = main.join(".git/worktrees/wt");
    fs::create_dir_all(main.join(".git/info")).unwrap();
    fs::create_dir_all(&gitdir).unwrap();
    fs::write(main.join(".git/info/exclude"), "local.ts\n").unwrap();
    fs::write(gitdir.join("commondir"), "../..\n").unwrap();

    // Git writes an absolute `gitdir:` by default and a path relative to the
    // worktree root with `worktree.useRelativePaths`; both must resolve.
    let absolute = gitdir.display().to_string();
    for (name, target) in [
        ("wt_abs", absolute.as_str()),
        ("wt_rel", "../main/.git/worktrees/wt"),
    ] {
        let wt = dir.path().join(name);
        fs::create_dir(&wt).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {target}\n")).unwrap();
        fs::write(wt.join("keep.ts"), "k").unwrap();
        fs::write(wt.join("local.ts"), "l").unwrap();

        let results = walk_files(&wt, &[".ts"], &[]);
        assert_eq!(rel_sorted(&wt, &results), ["keep.ts"], "{name}");
    }
}

#[test]
fn missing_exclude_or_invalid_git_file_walks_normally() {
    let dir = tempdir().unwrap();
    let no_exclude = dir.path().join("no_exclude");
    fs::create_dir_all(no_exclude.join(".git/info")).unwrap();
    fs::write(no_exclude.join("a.ts"), "a").unwrap();
    assert!(load_git_info_exclude(&no_exclude).is_none());
    assert_eq!(
        rel_sorted(&no_exclude, &walk_files(&no_exclude, &[".ts"], &[])),
        ["a.ts"]
    );

    // An empty `gitdir:` must not resolve to the root and pick up `root/info/exclude`.
    for (name, contents) in [
        ("no_gitdir", "not a gitdir line\n"),
        ("empty_gitdir", "gitdir:\n"),
    ] {
        let bad_git_file = dir.path().join(name);
        fs::create_dir_all(bad_git_file.join("info")).unwrap();
        fs::write(bad_git_file.join("info/exclude"), "a.ts\n").unwrap();
        fs::write(bad_git_file.join(".git"), contents).unwrap();
        fs::write(bad_git_file.join("a.ts"), "a").unwrap();
        assert!(load_git_info_exclude(&bad_git_file).is_none(), "{name}");
        assert_eq!(
            rel_sorted(&bad_git_file, &walk_files(&bad_git_file, &[".ts"], &[])),
            ["a.ts"],
            "{name}"
        );
    }
}
