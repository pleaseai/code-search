//! Source identity: the one normalizer behind the on-disk cache key
//! ([`resolve_cache_dir`](super::cache::resolve_cache_dir)), the MCP session
//! key, the orphan sweep, [`CspIndex::merge`](super::index::CspIndex::merge)'s
//! duplicate check, and the `repo`-list de-duplication. One function, so a
//! source the cache keys as one repo is never merged as two (or the reverse).

use std::path::{Component, Path, PathBuf};

use crate::indexing::cache::{home_dir, is_url_scheme};
use crate::utils::is_git_url;

/// Upstream's source normalization (`cache_key` / `_normalize_source`), plus a
/// canonical form for git URLs (csp-only, #205).
///
/// A git URL — anything `is_git_url` accepts, the classifier
/// `load_or_build_index` uses to pick `from_git` — is keyed by
/// [`canonical_git_url`], so `https://host/o/r`, `https://host/o/r/`,
/// `https://host/o/r.git` and `https://HOST/o/r` are one source. Any other
/// `scheme://` source stays as written. Neither is absolutized against the cwd.
///
/// A local path has `~` expanded and is canonicalized
/// (`Path(s).expanduser().resolve()`), which resolves symlinks before `..`:
/// with `link -> /elsewhere/dir`, `link/../x` names `/elsewhere/x`, not `./x`.
/// A path that can't be canonicalized (it doesn't exist yet) is normalized
/// lexically instead, as Python's non-strict `resolve` does, so it still keys
/// deterministically.
pub(crate) fn source_key(source: &str) -> String {
    if is_git_url(source) {
        return canonical_git_url(source);
    }
    if is_url_scheme(source) {
        return source.to_string();
    }
    resolve_local(source)
}

/// Whether [`source_key`] keys `source` as a URL rather than a local path.
pub(crate) fn is_remote(source: &str) -> bool {
    is_git_url(source) || is_url_scheme(source)
}

/// The first spelling of each distinct source in `sources`, in order: two
/// entries are the same source when their [`source_key`]s agree (`./r`, `r/`
/// and a symlink to `r`; `https://host/o/r` and `https://host/o/r.git`). A
/// caller loads each survivor under the spelling given, so the repo is cloned
/// or walked from what the caller wrote.
pub fn dedup_sources<S: AsRef<str>>(sources: &[S]) -> Vec<&str> {
    let mut keys: Vec<String> = Vec::with_capacity(sources.len());
    let mut unique = Vec::with_capacity(sources.len());
    for source in sources {
        let key = source_key(source.as_ref());
        if !keys.contains(&key) {
            keys.push(key);
            unique.push(source.as_ref());
        }
    }
    unique
}

/// Canonical form of a git URL, for keying and de-duplication only (the repo
/// is still cloned from the spelling the caller gave): the scheme and host
/// lower-cased, then a trailing `/` and a trailing `.git` dropped. The path
/// keeps its case, since not every host is case-insensitive. scp-style
/// `user@host:path` gets the same treatment but stays its own spelling — it is
/// never mapped onto `ssh://` or `https://`. `file://` URLs name local paths,
/// where `r` and `r.git` can be two directories, so they stay as written.
fn canonical_git_url(url: &str) -> String {
    if url.starts_with("file://") {
        return url.to_string();
    }
    let (prefix, path) = match url.find("://") {
        Some(pos) => {
            let scheme = url[..pos].to_ascii_lowercase();
            let rest = &url[pos + 3..];
            let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            (format!("{scheme}://{}", lower_host(authority)), path)
        }
        // `is_git_url` only accepts scp syntax here: `user@host:path`.
        None => {
            let colon = url.find(':').unwrap_or(url.len());
            let (authority, path) = url.split_at(colon);
            (lower_host(authority), path)
        }
    };
    format!("{prefix}{}", trim_repo_path(path))
}

/// `authority` with its host (and port) lower-cased; the `user@` part keeps
/// its case.
fn lower_host(authority: &str) -> String {
    match authority.rfind('@') {
        Some(at) => format!(
            "{}{}",
            &authority[..=at],
            authority[at + 1..].to_ascii_lowercase()
        ),
        None => authority.to_ascii_lowercase(),
    }
}

/// Drop trailing `/`s, then a `.git` suffix unless `.git` is the whole last
/// segment.
fn trim_repo_path(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    match path.strip_suffix(".git") {
        Some(stem) if !stem.is_empty() && !stem.ends_with(['/', ':']) => stem,
        _ => path,
    }
}

fn resolve_local(source: &str) -> String {
    let expanded = match source.strip_prefix('~') {
        Some("") => home_dir(),
        Some(rest) if rest.starts_with(['/', std::path::MAIN_SEPARATOR]) => {
            home_dir().join(&rest[1..])
        }
        _ => PathBuf::from(source),
    };
    let absolute = std::path::absolute(&expanded).unwrap_or(expanded);
    match absolute.canonicalize() {
        // Resolves symlinks (and Windows junctions), so two spellings of one
        // repo are caught as the same source.
        Ok(resolved) => strip_verbatim(&resolved.to_string_lossy()),
        Err(_) => normalize_lexically(&absolute)
            .to_string_lossy()
            .into_owned(),
    }
}

/// Drop the `\\?\` verbatim prefix Windows `canonicalize` adds, giving the
/// spelling Python's `resolve` returns (`C:\x`, `\\server\share\x`).
fn strip_verbatim(path: &str) -> String {
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(path).to_string()
    }
}

/// Drop `.` components (and a trailing separator) and fold `..` into its
/// parent, without touching disk. Only the platform separator splits
/// components, so on Unix a `\` stays an ordinary filename byte.
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests;
