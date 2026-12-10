//! Gitignore-aware file walking. Port of semble `index/file_walker.py`.
//!
//! Uses the `ignore` crate's `Gitignore` matcher in place of upstream's
//! `pathspec.GitIgnoreSpec`; its `Match::{None, Ignore, Whitelist}` gives the
//! ignored / re-included decision upstream reads off each pattern's `include`.
//! The negation-with-extension "bypass" (`found`) is reproduced with
//! per-pattern matchers, as upstream `_is_ignored` loops over its patterns.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;

/// Default directories always ignored when walking (gitignore directory
/// semantics via the trailing `/`). The Python original uses `.semble/`; csp
/// uses `.csp/`.
pub const DEFAULT_IGNORED_DIRS: &[&str] = &[
    ".git/",
    ".hg/",
    ".svn/",
    "__pycache__/",
    "node_modules/",
    ".venv/",
    "venv/",
    ".tox/",
    ".mypy_cache/",
    ".pytest_cache/",
    ".ruff_cache/",
    ".cache/",
    ".csp/",
    ".next/",
    "dist/",
    "build/",
    ".eggs/",
];

/// A single parsed ignore pattern (in source order).
pub struct ParsedPattern {
    /// Pattern text without the leading `!`.
    pub pattern: String,
    /// Whether the source line began with `!`.
    pub negated: bool,
    /// Whether the pattern (trailing `/` stripped) has a file-extension suffix.
    pub has_ext_suffix: bool,
    matcher: Gitignore,
}

/// Merged ignore patterns sourced from one directory's ignore files.
pub struct IgnoreSpec {
    base: PathBuf,
    aggregate: Gitignore,
    pub patterns: Vec<ParsedPattern>,
    /// True when at least one negated pattern has an extension suffix.
    pub has_negated_ext_pattern: bool,
}

/// Result of [`is_ignored`]: `ignored` is the final decision; `found` signals a
/// negation pattern with an extension suffix won, letting the file bypass the
/// extension allowlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IgnoreCheck {
    pub ignored: bool,
    pub found: bool,
}

/// Node `path.extname`: the final `.ext` of the basename, or `""` for a
/// dotfile / no extension.
fn ext_name(path: &str) -> &str {
    let base = match path.rfind(['/', '\\']) {
        Some(i) => &path[i + 1..],
        None => path,
    };
    match base.rfind('.') {
        Some(0) | None => "",
        Some(i) => &base[i..],
    }
}

fn has_extension_suffix(pattern: &str) -> bool {
    let stripped = pattern.trim_end_matches('/');
    !ext_name(stripped).is_empty()
}

fn build_spec(base: &Path, lines: &[String]) -> IgnoreSpec {
    let mut aggregate = GitignoreBuilder::new(base);
    let mut patterns = Vec::new();

    for raw_line in lines {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let _ = aggregate.add_line(None, line);

        let negated = trimmed.starts_with('!');
        let pattern = if negated { &trimmed[1..] } else { trimmed };
        if pattern.is_empty() {
            continue;
        }

        let mut pat_builder = GitignoreBuilder::new(base);
        let _ = pat_builder.add_line(None, pattern);
        let matcher = pat_builder.build().unwrap_or_else(|_| Gitignore::empty());

        patterns.push(ParsedPattern {
            pattern: pattern.to_string(),
            negated,
            has_ext_suffix: has_extension_suffix(pattern),
            matcher,
        });
    }

    let has_negated_ext_pattern = patterns.iter().any(|p| p.negated && p.has_ext_suffix);
    let aggregate = aggregate.build().unwrap_or_else(|_| Gitignore::empty());

    IgnoreSpec {
        base: base.to_path_buf(),
        aggregate,
        patterns,
        has_negated_ext_pattern,
    }
}

/// Load `.gitignore` and `.cspignore` from `directory`, merged into one spec,
/// or `None` when neither file is present.
pub fn load_ignore_for_dir(directory: &Path) -> Option<IgnoreSpec> {
    let mut lines: Vec<String> = Vec::new();
    for name in [".gitignore", ".cspignore"] {
        let path = directory.join(name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            for line in text.split('\n') {
                lines.push(line.to_string());
            }
        }
    }
    if lines.is_empty() {
        return None;
    }
    Some(build_spec(directory, &lines))
}

/// Resolve the git directory that holds `info/exclude` for the repo at `root`.
/// A plain checkout has a `.git` directory. A linked worktree has a `.git` file
/// whose `gitdir:` line points at `.git/worktrees/<name>`, and that directory's
/// `commondir` points back at the shared git dir.
fn resolve_common_git_dir(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if git.is_dir() {
        return Some(git);
    }
    let text = std::fs::read_to_string(&git).ok()?;
    // Git's gitfile format: the first line is `gitdir: <path>`.
    let gitdir = text.lines().next()?.trim().strip_prefix("gitdir:")?.trim();
    if gitdir.is_empty() {
        return None;
    }
    let gitdir = root.join(gitdir);
    match std::fs::read_to_string(gitdir.join("commondir")) {
        Ok(common) => Some(gitdir.join(common.trim())),
        Err(_) => Some(gitdir),
    }
}

/// Load `.git/info/exclude` for the repo rooted at `root` (following a linked
/// worktree to its common git dir), or `None` when there is no exclude file.
/// Mirrors semble's `_load_git_info_exclude`: only the search root's repo is
/// considered, and a missing or unreadable file is skipped silently.
pub fn load_git_info_exclude(root: &Path) -> Option<IgnoreSpec> {
    let exclude = resolve_common_git_dir(root)?.join("info").join("exclude");
    let text = std::fs::read_to_string(exclude).ok()?;
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    Some(build_spec(root, &lines))
}

/// Check whether a path is ignored by any of the provided specs (later matches
/// override earlier ones — standard gitignore semantics).
pub fn is_ignored(file_path: &Path, is_dir: bool, specs: &[&IgnoreSpec]) -> IgnoreCheck {
    let mut ignored = false;
    let mut found = false;

    for spec in specs {
        let Ok(rel) = file_path.strip_prefix(&spec.base) else {
            continue;
        };
        if rel.as_os_str().is_empty() {
            continue;
        }

        match spec.aggregate.matched(rel, is_dir) {
            Match::None => continue,
            Match::Ignore(_) => {
                ignored = true;
                found = false;
            }
            Match::Whitelist(_) => {
                if !spec.has_negated_ext_pattern {
                    ignored = false;
                    found = false;
                    continue;
                }
                // Per-pattern walk to determine `found` accurately; last
                // matching pattern wins.
                for pattern in &spec.patterns {
                    if pattern.matcher.matched(rel, is_dir).is_none() {
                        continue;
                    }
                    ignored = !pattern.negated;
                    found = !ignored && pattern.has_ext_suffix;
                }
            }
        }
    }

    IgnoreCheck { ignored, found }
}

fn walk(
    dir: &Path,
    inherited: &[&IgnoreSpec],
    extensions: &HashSet<String>,
    out: &mut Vec<PathBuf>,
) {
    let dir_spec = load_ignore_for_dir(dir);
    let mut specs: Vec<&IgnoreSpec> = inherited.to_vec();
    if let Some(ref spec) = dir_spec {
        specs.push(spec);
    }

    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);

    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let full = entry.path();
        let is_dir = file_type.is_dir();
        let check = is_ignored(&full, is_dir, &specs);
        if check.ignored {
            continue;
        }

        if is_dir {
            walk(&full, &specs, extensions, out);
        } else if file_type.is_file() {
            let name = entry.file_name();
            let ext = ext_name(&name.to_string_lossy()).to_ascii_lowercase();
            if check.found || extensions.contains(&ext) {
                out.push(full);
            }
        }
    }
}

/// Walk `root`, returning files whose extension is in `extensions`, skipping
/// ignored paths. [`DEFAULT_IGNORED_DIRS`] plus any `extra` patterns are always
/// applied, as are the root repository's `.git/info/exclude` patterns, and
/// `.gitignore`/`.cspignore` files are honoured recursively.
pub fn walk_files(root: &Path, extensions: &[&str], extra: &[&str]) -> Vec<PathBuf> {
    let extensions_set: HashSet<String> =
        extensions.iter().map(|e| e.to_ascii_lowercase()).collect();

    let mut dir_patterns: Vec<String> =
        DEFAULT_IGNORED_DIRS.iter().map(|s| s.to_string()).collect();
    dir_patterns.sort();
    dir_patterns.extend(extra.iter().map(|s| s.to_string()));

    let base_spec = build_spec(root, &dir_patterns);
    let exclude_spec = load_git_info_exclude(root);
    let mut specs = vec![&base_spec];
    specs.extend(exclude_spec.as_ref());
    let mut out = Vec::new();
    walk(root, &specs, &extensions_set, &mut out);
    out
}

#[cfg(test)]
mod tests;
