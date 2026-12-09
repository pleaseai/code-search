//! Source identity: the one normalizer behind the on-disk cache key
//! ([`resolve_cache_dir`](super::cache::resolve_cache_dir)), the MCP session
//! key, the orphan sweep, [`CspIndex::merge`](super::index::CspIndex::merge)'s
//! duplicate check, and the `repo`-list de-duplication. One function, so a
//! source the cache keys as one repo is never merged as two (or the reverse).

use std::path::{Component, Path, PathBuf};

use crate::indexing::cache::{home_dir, is_url_scheme};
use crate::utils::is_git_url;

/// Upstream's source normalization (`cache_key` / `_normalize_source`): a URL
/// as written, a local path with `~` expanded and resolved to an absolute path
/// (`Path(s).expanduser().resolve()`).
///
/// URLs are any `scheme://` source or anything `is_git_url` accepts, including
/// scp-style `user@host:path` — the same classifier `load_or_build_index` uses
/// to pick `from_git`, so a remote never gets absolutized against the cwd.
///
/// A local path is canonicalized, which resolves symlinks before `..`: with
/// `link -> /elsewhere/dir`, `link/../x` names `/elsewhere/x`, not `./x`. A
/// path that can't be canonicalized (it doesn't exist yet) is normalized
/// lexically instead, as Python's non-strict `resolve` does, so it still keys
/// deterministically.
pub(crate) fn source_key(source: &str) -> String {
    if is_url_scheme(source) || is_git_url(source) {
        return source.to_string();
    }
    resolve_local(source)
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
