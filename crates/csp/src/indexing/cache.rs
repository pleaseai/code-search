//! Global on-disk index cache location + content hashing: the cache-location
//! half of semble `cache.py`, adapted to csp's global content-hash cache
//! (ADR-0002):
//!
//! - `resolve_cache_dir` — deterministic cache dir for a (source, content, ref) triple.
//! - `resolve_index_root` — `<home>/index`, parent of every cache leaf.
//! - `compute_content_hash` — order-independent sha256 of a file set.
//! - `ensure_cache_dir` — create the `~/.csp → index → leaf` chain with 0700 permissions (NFR-003), tightening any pre-existing directory (Unix).
//! - `clear_index_cache` — safety-guarded removal of the index root only.
//! - `clear_orphan_indexes` — remove entries whose local source path is gone, or
//!   that sit under a cache key the current code no longer computes.
//!
//! The build-or-reuse orchestration (`load_or_build_index`) lives in
//! `cache_orchestrator`.
//!
//! The cache key JSON (`{"sourceId":…,"content":[…],"ref":…}`) and the
//! content-hash byte stream (`"<utf16-len>:<path>"` + raw bytes) are frozen.
//! Changing the cache key JSON moves every cache leaf under `~/.csp/index/`;
//! changing the content-hash byte stream leaves the leaves in place but makes
//! every local-source manifest's recorded `content_hash` mismatch, so each
//! index is rebuilt on its next load (ADR-0002, ADR-0005).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::indexing::index::{CacheKeyInputs, INDEX_SCHEMA_VERSION};
use crate::indexing::source::source_key;
use crate::types::ContentType;
use crate::utils::is_git_url;

/// Owner-only permissions for every cache directory (NFR-003).
#[cfg(unix)]
const CACHE_DIR_MODE: u32 = 0o700;

/// Hex characters kept from the full sha256 digest for the cache key.
const KEY_LENGTH: usize = 32;

/// Location overrides shared by the cache helpers.
#[derive(Debug, Default, Clone)]
pub struct CacheLocation {
    /// Override for the `~/.csp` home (defaults to `$HOME/.csp`).
    pub base_dir: Option<PathBuf>,
    /// Git ref participating in the cache key, for `from_git`.
    pub git_ref: Option<String>,
}

/// A single file's identity for content hashing: relative path + raw bytes.
pub struct CacheFile {
    pub path: String,
    pub content: Vec<u8>,
}

/// Outcome of [`clear_index_cache`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearIndexResult {
    /// The index root that was targeted (`<home>/index`).
    pub path: PathBuf,
    /// True when an existing index root was removed.
    pub cleared: bool,
    /// Number of top-level cache entries removed (0 when nothing existed).
    pub entries: usize,
}

/// Why [`clear_orphan_indexes`] removed an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrphanKind {
    /// The local source path the manifest records no longer exists.
    SourceGone,
    /// The source still exists, but the entry sits under a key the current code
    /// no longer computes for it (e.g. after #207 changed how sources are
    /// keyed), so no load will ever read it again.
    StaleKey,
}

/// A cache entry removed by [`clear_orphan_indexes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanIndex {
    /// The removed entry directory (`<home>/index/<key>`).
    pub path: PathBuf,
    /// The source the entry's manifest recorded.
    pub source_id: String,
    /// Why the entry was removed.
    pub kind: OrphanKind,
}

pub(crate) fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn cache_home(loc: &CacheLocation) -> PathBuf {
    loc.base_dir
        .clone()
        .unwrap_or_else(|| home_dir().join(".csp"))
}

fn to_hex(digest: &[u8]) -> String {
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn is_url_scheme(source: &str) -> bool {
    let Some(pos) = source.find("://") else {
        return false;
    };
    let scheme = &source[..pos];
    let mut chars = scheme.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphabetic() => scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')),
        _ => false,
    }
}

#[derive(Serialize)]
struct CacheKeyPayload {
    #[serde(rename = "sourceId")]
    source_id: String,
    content: Vec<&'static str>,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
}

/// Resolve the cache directory for an indexed source: `<home>/index/<key>`,
/// where `key` is a sha256 (first 32 hex chars) over the normalized source, the
/// order-normalized content selection, and the optional git ref.
pub fn resolve_cache_dir(source: &str, content: &[ContentType], loc: &CacheLocation) -> PathBuf {
    // The canonical list's names are hashed in alphabetical order, the order
    // this key has always used, so existing cache entries keep their key.
    let mut content_key: Vec<&'static str> = ContentType::normalize(content)
        .into_iter()
        .map(ContentType::as_str)
        .collect();
    content_key.sort_unstable();

    let payload = CacheKeyPayload {
        source_id: source_key(source),
        content: content_key,
        git_ref: loc.git_ref.clone(),
    };
    let json = serde_json::to_string(&payload).expect("cache key payload is serializable");

    let mut hasher = Sha256::new();
    hasher.update(json.as_bytes());
    let digest = to_hex(&hasher.finalize());

    cache_home(loc).join("index").join(&digest[..KEY_LENGTH])
}

/// The root holding every cached index (`<home>/index`) — the only directory
/// [`clear_index_cache`] may remove.
pub fn resolve_index_root(loc: &CacheLocation) -> PathBuf {
    cache_home(loc).join("index")
}

/// Order-independent sha256 (hex) of a file set: files are sorted by path, then
/// each `"<utf16-len>:<path>"` prefix and the raw content bytes are folded in.
pub fn compute_content_hash(files: &[CacheFile]) -> String {
    let mut sorted: Vec<&CacheFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let mut hasher = Sha256::new();
    for file in sorted {
        update_content_hash(&mut hasher, &file.path, &file.content);
    }
    to_hex(&hasher.finalize())
}

/// Compute the same content hash while reading one file at a time, avoiding
/// retention of every file body for large repositories. Unreadable files are
/// skipped, matching the indexer's existing best-effort collection behavior.
pub(crate) fn compute_content_hash_from_paths(mut files: Vec<(String, PathBuf)>) -> String {
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (relative_path, path) in files {
        let Ok(content) = std::fs::read(path) else {
            continue;
        };
        update_content_hash(&mut hasher, &relative_path, &content);
    }
    to_hex(&hasher.finalize())
}

/// sha256 (hex) of raw bytes — the per-file hash recorded in the index's file
/// manifest for incremental reindexing.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    to_hex(&hasher.finalize())
}

fn update_content_hash(hasher: &mut Sha256, path: &str, content: &[u8]) {
    let len16 = path.encode_utf16().count();
    hasher.update(format!("{len16}:{path}").as_bytes());
    hasher.update(content);
}

/// Directories from `home` down to `leaf` (inclusive), home-first. When `leaf`
/// is not under `home`, only `leaf` is returned.
fn chain_to(leaf: &Path, home: &Path) -> Vec<PathBuf> {
    let mut segments = Vec::new();
    let mut current = leaf.to_path_buf();
    loop {
        segments.push(current.clone());
        if current == home {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        if parent == current || !current.starts_with(home) {
            break;
        }
        current = parent.to_path_buf();
    }
    segments.reverse();
    segments
}

/// Ensure the `~/.csp → index → leaf` chain exists with 0700 permissions
/// (Unix), tightening any pre-existing directory in the chain.
pub fn ensure_cache_dir(dir: &Path, loc: &CacheLocation) -> Result<(), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create cache dir {}: {e}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let home = cache_home(loc);
        for segment in chain_to(dir, &home) {
            std::fs::set_permissions(&segment, std::fs::Permissions::from_mode(CACHE_DIR_MODE))
                .map_err(|e| {
                    format!("failed to set 0700 on cache dir {}: {e}", segment.display())
                })?;
        }
    }
    #[cfg(not(unix))]
    let _ = loc;
    Ok(())
}

/// Resolve the canonical index root the clear commands may delete under.
/// Safety-critical (AC-015): the resolved target must be the direct `index`
/// child of the resolved home, so a symlinked or misconfigured root cannot
/// escalate into a wider delete. `Ok(None)` when no index root exists yet.
fn guarded_index_root(loc: &CacheLocation) -> Result<Option<PathBuf>, String> {
    let home = cache_home(loc);
    let index_root = resolve_index_root(loc);
    if !index_root.exists() {
        return Ok(None);
    }

    // Resolve symlinks before the guard so a symlinked `index` (or home) cannot
    // redirect the delete outside the cache tree.
    let real_index_root = std::fs::canonicalize(&index_root).map_err(|e| e.to_string())?;
    let real_home = if home.exists() {
        std::fs::canonicalize(&home).map_err(|e| e.to_string())?
    } else {
        home.clone()
    };

    let basename_ok = real_index_root.file_name().is_some_and(|n| n == "index");
    let parent_ok = real_index_root.parent() == Some(real_home.as_path());
    if !basename_ok || !parent_ok {
        return Err(format!(
            "Refusing to clear unsafe index path: {}",
            real_index_root.display()
        ));
    }
    Ok(Some(real_index_root))
}

/// Remove the cached-index root (`<home>/index`) and report how many entries it
/// held. Deletes *only* the `index` directory (see [`guarded_index_root`]).
pub fn clear_index_cache(loc: &CacheLocation) -> Result<ClearIndexResult, String> {
    let index_root = resolve_index_root(loc);
    let Some(real_index_root) = guarded_index_root(loc)? else {
        return Ok(ClearIndexResult {
            path: index_root,
            cleared: false,
            entries: 0,
        });
    };

    let entries = std::fs::read_dir(&real_index_root)
        .map(Iterator::count)
        .unwrap_or(0);
    std::fs::remove_dir_all(&real_index_root).map_err(|e| e.to_string())?;

    Ok(ClearIndexResult {
        path: index_root,
        cleared: true,
        entries,
    })
}

/// True when `name` has the shape [`resolve_cache_dir`] produces for a cache
/// leaf: the first [`KEY_LENGTH`] lowercase hex chars of a sha256. Mirrors
/// upstream `_clear_orphans`' `_SHA_256_REGEX` guard, so stray directories a
/// user (or another tool) dropped into `~/.csp/index/` are never swept.
fn is_cache_key_name(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| {
        n.len() == KEY_LENGTH
            && n.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// The manifest fields the orphan sweep needs. Serde skips every other field
/// (notably the per-file `files` map) without building a value tree. All but
/// `sourceId` are kept loose, so a field the stale-key check cannot use only
/// skips that check, never the source-gone one.
#[derive(serde::Deserialize)]
struct ManifestKeyFields {
    #[serde(rename = "sourceId")]
    source_id: Option<String>,
    #[serde(rename = "schemaVersion")]
    schema_version: Option<serde_json::Value>,
    content: Option<serde_json::Value>,
    #[serde(rename = "cacheKey")]
    cache_key: Option<serde_json::Value>,
}

/// What the sweep knows about one entry, from its manifest.
struct EntryManifest {
    source_id: String,
    schema_version: Option<u64>,
    content: Option<Vec<ContentType>>,
    /// The key inputs the manifest records (`cacheKey`); `None` when it
    /// predates the field.
    cache_key: Option<CacheKeyInputs>,
    /// A `cacheKey` is present but malformed.
    bad_cache_key: bool,
}

/// Read the fields the sweep needs out of `<dir>/manifest.json`, or `None`
/// when the file is absent, unparseable, or records no string source.
/// Deliberately does not go through `read_manifest`: a full parse also
/// deserializes the per-file manifest, which holds an entry for every indexed
/// file.
fn read_entry_manifest(dir: &Path) -> Option<EntryManifest> {
    let raw = std::fs::read_to_string(dir.join("manifest.json")).ok()?;
    let fields: ManifestKeyFields = serde_json::from_str(&raw).ok()?;
    let source_id = fields.source_id.filter(|s| !s.is_empty())?;
    let (cache_key, bad_cache_key) = match fields.cache_key {
        None | Some(serde_json::Value::Null) => (None, false),
        Some(raw) => match serde_json::from_value::<CacheKeyInputs>(raw) {
            Ok(inputs) => (Some(inputs), false),
            Err(_) => (None, true),
        },
    };
    Some(EntryManifest {
        source_id,
        schema_version: fields
            .schema_version
            .as_ref()
            .and_then(serde_json::Value::as_u64),
        content: fields
            .content
            .and_then(|raw| serde_json::from_value(raw).ok()),
        cache_key,
        bad_cache_key,
    })
}

/// Whether the entry in `dir` sits under a key the current code would not
/// compute for its recorded source, content and ref — so no load reads it
/// again. Conservative: any doubt keeps the entry.
///
/// - A local entry is judged by the source `cacheKey` recorded (already
///   resolved, so a retargeted symlink still names the tree that was
///   indexed), else by `sourceId`. Re-resolving an existing canonical path
///   gives it back unchanged. A git entry is always judged by `sourceId`,
///   the spelling the key was computed from: canonicalizing a URL twice is
///   not a no-op (`r.git.git` → `r.git` → `r`).
/// - Only git URLs and absolute local paths whose source canonicalizes (it
///   exists and is reachable) are judged: an unreachable path would key
///   lexically and could differ from the key it was built under.
/// - An entry written by a newer schema is left to that build, whose key
///   formula may differ.
/// - Without a recorded `cacheKey`, the ref is unknown. The key is recomputed
///   without one; a mismatch removes the entry only when its schema is older
///   than [`INDEX_SCHEMA_VERSION`], because no load can use such an entry anyway
///   (a schema mismatch rebuilds it). A current-schema entry without `cacheKey`
///   may have been built with a `--ref` and is kept.
fn has_stale_key(dir: &Path, entry: &EntryManifest, loc: &CacheLocation) -> bool {
    let source = match &entry.cache_key {
        Some(inputs) if !is_git_url(&entry.source_id) => inputs.source.as_str(),
        _ => entry.source_id.as_str(),
    };
    let judgeable = if is_git_url(source) {
        true
    } else {
        !is_url_scheme(source)
            && Path::new(source).is_absolute()
            && std::fs::canonicalize(source).is_ok()
    };
    if !judgeable || entry.bad_cache_key {
        return false;
    }
    let (Some(schema), Some(content)) = (entry.schema_version, entry.content.as_deref()) else {
        return false;
    };
    if schema > u64::from(INDEX_SCHEMA_VERSION) {
        return false;
    }
    let (git_ref, ref_known) = match &entry.cache_key {
        Some(inputs) => (inputs.git_ref.clone(), true),
        None => (None, false),
    };
    if !ref_known && schema == u64::from(INDEX_SCHEMA_VERSION) {
        // Only a mismatch could remove it, and without the ref a mismatch is
        // indistinguishable from a `--ref` entry.
        return false;
    }
    let current = resolve_cache_dir(
        source,
        content,
        &CacheLocation {
            base_dir: loc.base_dir.clone(),
            git_ref,
        },
    );
    current.file_name() != dir.file_name()
}

/// Whether `source_id` names a path that is known to be gone — a genuine
/// `NotFound`, as opposed to one that merely cannot be reached right now
/// (`PermissionDenied`, a stale network handle, an I/O error). `Path::exists`
/// collapses both into `false`, which would delete live caches for sources
/// under a directory whose permissions temporarily deny traversal. A source
/// below an *unmounted* volume is not distinguishable from a deleted one at
/// this level — its path is simply absent — and is swept, as upstream does.
///
/// Both the recorded spelling and its [`source_key`] (lexical here: a
/// `NotFound` path can't be canonicalized) must be `NotFound`: `from_path` records `std::path::absolute`, which does **not**
/// collapse `..`, and the kernel resolves `..` component-by-component. So
/// `csp search "q" ../b` records `/cwd/../b`, and deleting `/cwd` alone makes
/// that spelling `NotFound` while `/b` — the actual source — is still there.
/// Requiring both to be absent keeps the sweep conservative: a lexical
/// collapse that crosses a symlink can only ever *keep* a cache entry.
fn source_is_gone(source_id: &str) -> bool {
    fn is_not_found(path: &str) -> bool {
        matches!(
            std::fs::metadata(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        )
    }
    if !is_not_found(source_id) {
        return false;
    }
    let normalized = source_key(source_id);
    normalized == source_id || is_not_found(&normalized)
}

/// Remove cached indexes that no load will read again (port of upstream
/// `_clear_orphans`, semble#243, extended by #209):
///
/// - [`OrphanKind::SourceGone`]: the manifest records an absolute, local
///   `sourceId` that is now `NotFound`.
/// - [`OrphanKind::StaleKey`]: the source still exists (or is a git URL), but
///   the entry's directory name is not the key [`resolve_cache_dir`] computes
///   today from the manifest's source, content and ref (see [`has_stale_key`]
///   for the cases left alone). The entry under the current key is never
///   removed.
///
/// An entry is considered only when it is a real directory with a
/// cache-key-shaped name. Unreadable or malformed manifests, relative
/// `sourceId`s (which would be judged against the caller's cwd), and sources
/// that merely cannot be reached are left untouched. Returns the removed
/// entries, sorted by path. `clear all` deliberately does not include this pass.
pub fn clear_orphan_indexes(loc: &CacheLocation) -> Result<Vec<OrphanIndex>, String> {
    let Some(real_index_root) = guarded_index_root(loc)? else {
        return Ok(Vec::new());
    };

    // Traversal errors surface instead of being skipped: a silently dropped
    // entry would let an incomplete sweep report "no orphans found".
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(&real_index_root).map_err(|e| {
        format!(
            "failed to read index root {}: {e}",
            real_index_root.display()
        )
    })? {
        let entry =
            entry.map_err(|e| format!("failed to read {}: {e}", real_index_root.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("failed to read {}: {e}", entry.path().display()))?;
        // Real directories only: a symlinked entry could point outside the cache.
        if file_type.is_dir() {
            dirs.push(entry.path());
        }
    }
    dirs.sort();

    let mut removed = Vec::new();
    for dir in dirs {
        if !dir.file_name().is_some_and(is_cache_key_name) {
            continue;
        }
        let Some(entry) = read_entry_manifest(&dir) else {
            continue;
        };
        // Git entries are re-rooted to their URL by `from_git`, so the URL
        // check is what keeps a remote index (whose source is never a local
        // path) out of the source-gone test. `from_path` records
        // `std::path::absolute(root)`, so a local entry's source is always
        // absolute; anything else cannot be resolved without guessing a base
        // directory.
        let source = entry.source_id.as_str();
        let kind =
            if !is_git_url(source) && Path::new(source).is_absolute() && source_is_gone(source) {
                OrphanKind::SourceGone
            } else if has_stale_key(&dir, &entry, loc) {
                OrphanKind::StaleKey
            } else {
                continue;
            };
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("failed to remove {}: {e}", dir.display()))?;
        removed.push(OrphanIndex {
            path: dir,
            source_id: entry.source_id,
            kind,
        });
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn loc(base: &Path) -> CacheLocation {
        CacheLocation {
            base_dir: Some(base.to_path_buf()),
            git_ref: None,
        }
    }

    fn cfile(path: &str, content: &str) -> CacheFile {
        CacheFile {
            path: path.to_string(),
            content: content.as_bytes().to_vec(),
        }
    }

    // --- resolve_cache_dir ---

    #[test]
    fn cache_dir_is_under_index() {
        let base = Path::new("/some/home/.csp");
        let dir = resolve_cache_dir("/repo", &[ContentType::Code], &loc(base));
        assert!(dir.starts_with(base.join("index")));
    }

    #[test]
    fn cache_dir_deterministic() {
        let base = Path::new("/h/.csp");
        let a = resolve_cache_dir("/repo", &[ContentType::Code], &loc(base));
        let b = resolve_cache_dir("/repo", &[ContentType::Code], &loc(base));
        assert_eq!(a, b);
    }

    #[test]
    fn cache_dir_insensitive_to_content_order() {
        let base = Path::new("/h/.csp");
        let a = resolve_cache_dir("/repo", &[ContentType::Code, ContentType::Docs], &loc(base));
        let b = resolve_cache_dir("/repo", &[ContentType::Docs, ContentType::Code], &loc(base));
        assert_eq!(a, b);
    }

    /// The on-disk key as computed before #104: the input's names sorted
    /// alphabetically, without dedup.
    fn legacy_cache_dir(source: &str, content: &[ContentType], loc: &CacheLocation) -> PathBuf {
        let mut names: Vec<&'static str> = content.iter().map(|c| c.as_str()).collect();
        names.sort_unstable();
        let json = serde_json::to_string(&CacheKeyPayload {
            source_id: source_key(source),
            content: names,
            git_ref: loc.git_ref.clone(),
        })
        .unwrap();
        let digest = to_hex(&Sha256::digest(json.as_bytes()));
        cache_home(loc).join("index").join(&digest[..KEY_LENGTH])
    }

    #[test]
    fn cache_dir_is_unchanged_and_invariant_under_order_and_duplicates() {
        use crate::indexing::index::content_or_default;
        use ContentType::{Code, Config, Docs};
        let base = Path::new("/h/.csp");
        let at = |content: &[ContentType]| resolve_cache_dir("/repo", content, &loc(base));
        // Every non-empty selection in canonical form keeps its pre-#104 key.
        let subsets: [&[ContentType]; 7] = [
            &[Code],
            &[Docs],
            &[Config],
            &[Code, Docs],
            &[Code, Config],
            &[Docs, Config],
            &[Code, Docs, Config],
        ];
        for subset in subsets {
            let expected = legacy_cache_dir("/repo", subset, &loc(base));
            assert_eq!(at(subset), expected, "{subset:?}");
            let mut reversed = subset.to_vec();
            reversed.reverse();
            assert_eq!(at(&reversed), expected, "{reversed:?}");
            let doubled: Vec<ContentType> =
                subset.iter().chain(subset.iter().rev()).copied().collect();
            assert_eq!(at(&doubled), expected, "{doubled:?}");
        }
        assert_eq!(at(&[Config, Code, Docs]), at(&[Docs, Config, Code]));
        // `None` resolves to the default selection's key.
        assert_eq!(
            at(&content_or_default(None)),
            legacy_cache_dir("/repo", &[Code], &loc(base))
        );
    }

    #[test]
    fn cache_dir_differs_by_content() {
        let base = Path::new("/h/.csp");
        let a = resolve_cache_dir("/repo", &[ContentType::Code], &loc(base));
        let b = resolve_cache_dir("/repo", &[ContentType::Code, ContentType::Docs], &loc(base));
        assert_ne!(a, b);
    }

    #[test]
    fn cache_dir_relative_and_absolute_source_share_a_key() {
        let base = Path::new("/h/.csp");
        let cwd = std::env::current_dir().unwrap();
        let dot = resolve_cache_dir(".", &[ContentType::Code], &loc(base));
        let abs = resolve_cache_dir(&cwd.to_string_lossy(), &[ContentType::Code], &loc(base));
        assert_eq!(dot, abs);

        // Lexical detours resolve to the same absolute form.
        let sub = cwd.join("sub");
        let detour = resolve_cache_dir("./sub/../sub", &[ContentType::Code], &loc(base));
        let direct = resolve_cache_dir(&sub.to_string_lossy(), &[ContentType::Code], &loc(base));
        assert_eq!(detour, direct);
        assert_ne!(dot, detour);
    }

    #[test]
    fn cache_dir_relative_sources_key_by_their_absolute_form() {
        // Two different relative names must not collide, and each must equal
        // the key its absolute form produces — this is what makes `csp search`
        // from two repos with the default `.` land in two cache entries.
        let base = Path::new("/h/.csp");
        let cwd = std::env::current_dir().unwrap();
        let a = resolve_cache_dir("repo-a", &[ContentType::Code], &loc(base));
        let b = resolve_cache_dir("repo-b", &[ContentType::Code], &loc(base));
        assert_ne!(a, b);
        let a_abs = cwd.join("repo-a");
        assert_eq!(
            a,
            resolve_cache_dir(&a_abs.to_string_lossy(), &[ContentType::Code], &loc(base))
        );
    }

    /// On Unix `\\` is an ordinary filename byte, so two distinct repos must not
    /// collapse onto one cache leaf.
    #[cfg(unix)]
    #[test]
    fn cache_dir_keeps_unix_backslash_paths_distinct() {
        let base = Path::new("/h/.csp");
        let escaped = resolve_cache_dir("/repos/a\\b", &[ContentType::Code], &loc(base));
        let nested = resolve_cache_dir("/repos/a/b", &[ContentType::Code], &loc(base));
        assert_ne!(escaped, nested);
        // A `..` must not be synthesizable out of a backslash either.
        let literal = resolve_cache_dir("/repos/x/..\\y", &[ContentType::Code], &loc(base));
        let traversed = resolve_cache_dir("/repos/y", &[ContentType::Code], &loc(base));
        assert_ne!(literal, traversed);
    }

    #[test]
    fn cache_dir_keeps_git_urls_verbatim() {
        let base = Path::new("/h/.csp");
        let a = resolve_cache_dir("https://x/r.git", &[ContentType::Code], &loc(base));
        let b = resolve_cache_dir("git@github.com:x/r.git", &[ContentType::Code], &loc(base));
        assert_ne!(a, b);
        // Re-resolving must not absolutize a URL against the cwd.
        assert_eq!(
            a,
            resolve_cache_dir("https://x/r.git", &[ContentType::Code], &loc(base))
        );
    }

    #[test]
    fn cache_dir_differs_by_source() {
        let base = Path::new("/h/.csp");
        let a = resolve_cache_dir("/repo-a", &[ContentType::Code], &loc(base));
        let b = resolve_cache_dir("/repo-b", &[ContentType::Code], &loc(base));
        assert_ne!(a, b);
    }

    #[test]
    fn cache_dir_differs_by_ref() {
        let base = Path::new("/h/.csp");
        let mut a_loc = loc(base);
        a_loc.git_ref = Some("main".to_string());
        let mut b_loc = loc(base);
        b_loc.git_ref = Some("dev".to_string());
        let a = resolve_cache_dir("https://x/r.git", &[ContentType::Code], &a_loc);
        let b = resolve_cache_dir("https://x/r.git", &[ContentType::Code], &b_loc);
        assert_ne!(a, b);
    }

    // --- compute_content_hash ---

    #[test]
    fn content_hash_order_independent() {
        let a = compute_content_hash(&[cfile("a.ts", "one"), cfile("b.ts", "two")]);
        let b = compute_content_hash(&[cfile("b.ts", "two"), cfile("a.ts", "one")]);
        assert_eq!(a, b);
    }

    #[test]
    fn content_hash_changes_with_content() {
        let a = compute_content_hash(&[cfile("a.ts", "hello")]);
        let b = compute_content_hash(&[cfile("a.ts", "hellp")]);
        assert_ne!(a, b);
    }

    #[test]
    fn content_hash_changes_with_path() {
        let a = compute_content_hash(&[cfile("a.ts", "x")]);
        let b = compute_content_hash(&[cfile("b.ts", "x")]);
        assert_ne!(a, b);
    }

    #[test]
    fn content_hash_bytes_equal_string() {
        let a = compute_content_hash(&[cfile("a.ts", "abc")]);
        let b = compute_content_hash(&[CacheFile {
            path: "a.ts".to_string(),
            content: vec![0x61, 0x62, 0x63],
        }]);
        assert_eq!(a, b);
    }

    #[test]
    fn streamed_content_hash_matches_in_memory_hash() {
        let dir = tempdir().unwrap();
        let a_path = dir.path().join("a.ts");
        let b_path = dir.path().join("b.ts");
        std::fs::write(&a_path, "one").unwrap();
        std::fs::write(&b_path, "two").unwrap();

        let streamed = compute_content_hash_from_paths(vec![
            ("b.ts".to_string(), b_path),
            ("a.ts".to_string(), a_path),
        ]);
        let in_memory = compute_content_hash(&[cfile("a.ts", "one"), cfile("b.ts", "two")]);
        assert_eq!(streamed, in_memory);
    }

    #[test]
    fn content_hash_is_hex_sha256() {
        let h = compute_content_hash(&[cfile("a.ts", "x")]);
        assert_eq!(h.len(), 64);
        assert!(h
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    // --- resolve_index_root ---

    #[test]
    fn index_root_is_home_index() {
        let base = Path::new("/h/.csp");
        assert_eq!(resolve_index_root(&loc(base)), base.join("index"));
    }

    #[test]
    fn cache_leaf_lives_under_index_root() {
        let base = Path::new("/h/.csp");
        let root = resolve_index_root(&loc(base));
        let leaf = resolve_cache_dir("/repo", &[ContentType::Code], &loc(base));
        assert!(leaf.starts_with(&root));
    }

    // --- ensure_cache_dir (Unix permissions) ---

    #[cfg(unix)]
    #[test]
    fn ensure_creates_chain_0700_and_tightens() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let leaf = resolve_cache_dir("/repo", &[ContentType::Code], &loc(&base));
        ensure_cache_dir(&leaf, &loc(&base)).unwrap();

        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&leaf), 0o700);
        assert_eq!(mode(&base.join("index")), 0o700);
        assert_eq!(mode(&base), 0o700);

        // Loosen, then re-ensure tightens back.
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(base.join("index"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        ensure_cache_dir(&leaf, &loc(&base)).unwrap();
        assert_eq!(mode(&base), 0o700);
        assert_eq!(mode(&base.join("index")), 0o700);
    }

    // --- clear_index_cache ---

    #[test]
    fn clear_removes_index_root_and_counts_entries() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let index_root = resolve_index_root(&loc(&base));
        std::fs::create_dir_all(index_root.join("key-a")).unwrap();
        std::fs::create_dir_all(index_root.join("key-b")).unwrap();
        std::fs::write(index_root.join("key-a/manifest.json"), "{}").unwrap();

        let result = clear_index_cache(&loc(&base)).unwrap();
        assert!(result.cleared);
        assert_eq!(result.entries, 2);
        assert_eq!(result.path, index_root);
        assert!(!index_root.exists());
    }

    #[test]
    fn clear_preserves_savings_and_home() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let index_root = resolve_index_root(&loc(&base));
        std::fs::create_dir_all(index_root.join("key-a")).unwrap();
        let savings = base.join("savings.jsonl");
        std::fs::write(&savings, "{\"call\":\"search\"}\n").unwrap();

        clear_index_cache(&loc(&base)).unwrap();
        assert!(!index_root.exists());
        assert!(savings.exists());
        assert!(base.exists());
    }

    #[test]
    fn clear_reports_missing_root() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let result = clear_index_cache(&loc(&base)).unwrap();
        assert!(!result.cleared);
        assert_eq!(result.entries, 0);
        assert_eq!(result.path, resolve_index_root(&loc(&base)));
    }

    #[cfg(unix)]
    #[test]
    fn clear_refuses_symlink_to_outside_target() {
        use std::os::unix::fs::symlink;
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let victim = tmp.path().join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("precious.txt"), "do not delete").unwrap();
        std::fs::create_dir_all(&base).unwrap();
        symlink(&victim, resolve_index_root(&loc(&base))).unwrap();

        let err = clear_index_cache(&loc(&base)).unwrap_err();
        assert!(err.contains("Refusing to clear unsafe"));
        assert!(victim.join("precious.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn clear_refuses_symlink_to_other_index_outside_home() {
        use std::os::unix::fs::symlink;
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let outside_index = tmp.path().join("elsewhere/index");
        std::fs::create_dir_all(&outside_index).unwrap();
        std::fs::write(outside_index.join("precious.txt"), "do not delete").unwrap();
        std::fs::create_dir_all(&base).unwrap();
        symlink(&outside_index, resolve_index_root(&loc(&base))).unwrap();

        let err = clear_index_cache(&loc(&base)).unwrap_err();
        assert!(err.contains("Refusing to clear unsafe"));
        assert!(outside_index.join("precious.txt").exists());
    }

    // --- clear_orphan_indexes ---

    fn manifest_json(source_id: &str, content: &[ContentType]) -> String {
        let manifest = crate::indexing::index::IndexManifest {
            schema_version: crate::indexing::index::INDEX_SCHEMA_VERSION,
            content_hash: "hash".to_string(),
            source_id: Some(source_id.to_string()),
            content: content.to_vec(),
            model_id: "model".to_string(),
            model_kind: Some("stub".to_string()),
            chunk_size: Some(750),
            retriever: Some("bm25".to_string()),
            sparse_model_id: None,
            chunker_fingerprint: None,
            files: Default::default(),
            cache_key: None,
        };
        serde_json::to_string(&manifest).unwrap()
    }

    /// Write a cache entry keyed exactly as `load_or_build_index` would for
    /// `source_id`, with a manifest recording that source.
    fn write_entry(source_id: &str, entry_loc: &CacheLocation) -> PathBuf {
        write_entry_keyed(source_id, source_id, entry_loc)
    }

    /// Write a cache entry whose directory is keyed on `key_source` but whose
    /// manifest records `manifest_source`. Production can split the two: the key
    /// also folds in `CacheLocation::git_ref`, which the manifest never records,
    /// and `from_path` keeps the `..` segments `source_key` collapses.
    fn write_entry_keyed(
        key_source: &str,
        manifest_source: &str,
        entry_loc: &CacheLocation,
    ) -> PathBuf {
        let dir = resolve_cache_dir(key_source, &[ContentType::Code], entry_loc);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            manifest_json(manifest_source, &[ContentType::Code]),
        )
        .unwrap();
        dir
    }

    #[test]
    fn orphans_removes_entry_whose_source_is_gone() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let gone = tmp.path().join("gone-repo");
        let dir = write_entry(&gone.to_string_lossy(), &loc(&base));

        let removed = clear_orphan_indexes(&loc(&base)).unwrap();
        assert_eq!(
            removed,
            vec![OrphanIndex {
                path: std::fs::canonicalize(&base)
                    .unwrap()
                    .join("index")
                    .join(dir.file_name().unwrap()),
                source_id: gone.to_string_lossy().into_owned(),
                kind: OrphanKind::SourceGone,
            }]
        );
        assert!(!dir.exists());
        assert!(resolve_index_root(&loc(&base)).exists());
    }

    /// Regression test for a sweep that filters on the entry directory's shape
    /// rather than on a re-derived key: the manifest's `sourceId` is the only
    /// thing consulted, so an entry stays sweepable however its key was spelled.
    #[test]
    fn orphans_removes_entry_keyed_by_a_relative_source() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let gone = tmp.path().join("gone-repo");
        let dir = write_entry_keyed(".", &gone.to_string_lossy(), &loc(&base));

        let removed = clear_orphan_indexes(&loc(&base)).unwrap();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].source_id, gone.to_string_lossy());
        assert!(!dir.exists());
    }

    /// A local entry built with `--ref` carries the ref in its key but not in
    /// its manifest, so it must still be swept once its source is gone.
    #[test]
    fn orphans_removes_local_entry_built_with_a_ref() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let gone = tmp.path().join("gone-repo");
        let mut ref_loc = loc(&base);
        ref_loc.git_ref = Some("main".to_string());
        let dir = write_entry(&gone.to_string_lossy(), &ref_loc);

        assert_eq!(clear_orphan_indexes(&loc(&base)).unwrap().len(), 1);
        assert!(!dir.exists());
    }

    #[test]
    fn orphans_keeps_entry_whose_source_exists() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let live = tmp.path().join("live-repo");
        std::fs::create_dir_all(&live).unwrap();
        let dir = write_entry(&live.to_string_lossy(), &loc(&base));

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(dir.join("manifest.json").exists());
    }

    #[test]
    fn orphans_keeps_git_entry() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let mut git_loc = loc(&base);
        git_loc.git_ref = Some("main".to_string());
        let with_ref = write_entry("https://github.com/x/y.git", &git_loc);
        // A ref-less git entry reproduces its own key exactly (`from_git`
        // re-roots the manifest to the URL), so `is_git_url` is the only thing
        // keeping it out of the sweep.
        let no_ref = write_entry("https://github.com/x/z.git", &loc(&base));

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(with_ref.join("manifest.json").exists());
        assert!(no_ref.join("manifest.json").exists());
    }

    /// A relative `sourceId` would be resolved against the caller's cwd, so it
    /// is never trusted — `from_path` always records an absolute path.
    #[test]
    fn orphans_keeps_entry_with_a_relative_source_id() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let dir = write_entry("gone-repo", &loc(&base));

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(dir.join("manifest.json").exists());
    }

    /// Only a directory named like a cache key is a csp cache entry; anything
    /// else under `~/.csp/index/` belongs to someone else.
    #[test]
    fn orphans_skips_dir_that_is_not_a_cache_key() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let gone = tmp.path().join("gone-repo");
        // Right length, wrong alphabet — and a plain name.
        for name in ["0123456789ABCDEF0123456789abcdef", "notes"] {
            let dir = resolve_index_root(&loc(&base)).join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("manifest.json"),
                manifest_json(&gone.to_string_lossy(), &[ContentType::Code]),
            )
            .unwrap();
        }

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(resolve_index_root(&loc(&base)).join("notes").exists());
    }

    #[test]
    fn orphans_skips_malformed_or_missing_manifest() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let root = resolve_index_root(&loc(&base));
        // Key-shaped names, so the manifest read is what rejects these.
        let malformed = root.join("0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&malformed).unwrap();
        std::fs::write(malformed.join("manifest.json"), "not json").unwrap();
        let missing = root.join("fedcba9876543210fedcba9876543210");
        std::fs::create_dir_all(&missing).unwrap();
        // A manifest that parses but records no source.
        let sourceless = root.join("00000000000000000000000000000000");
        std::fs::create_dir_all(&sourceless).unwrap();
        std::fs::write(sourceless.join("manifest.json"), r#"{"sourceId":""}"#).unwrap();
        std::fs::write(root.join("stray-file"), "x").unwrap();

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(malformed.exists());
        assert!(missing.exists());
        assert!(sourceless.exists());
        assert!(root.join("stray-file").exists());
    }

    /// A source that cannot be stat'd (an unreadable parent, a stale handle) is
    /// not the same as a source that was deleted — the cache must survive it.
    #[cfg(unix)]
    #[test]
    fn orphans_keeps_entry_whose_source_is_unreachable() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let vault = tmp.path().join("vault");
        let live = vault.join("repo");
        std::fs::create_dir_all(&live).unwrap();
        let dir = write_entry(&live.to_string_lossy(), &loc(&base));
        std::fs::set_permissions(&vault, std::fs::Permissions::from_mode(0o000)).unwrap();

        // Running as root ignores the permission bits; skip rather than assert.
        let blocked = std::fs::metadata(&live).is_err();
        let swept = clear_orphan_indexes(&loc(&base)).unwrap();
        std::fs::set_permissions(&vault, std::fs::Permissions::from_mode(0o700)).unwrap();
        if blocked {
            assert!(swept.is_empty());
            assert!(dir.join("manifest.json").exists());
        }
    }

    /// `from_path` records `std::path::absolute`, which keeps `..` segments, and
    /// the kernel resolves `..` component-by-component. Deleting only the
    /// intermediate directory must not make the still-present source look gone.
    #[test]
    fn orphans_keeps_entry_whose_source_id_traverses_a_deleted_parent() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let via = tmp.path().join("via");
        let live = tmp.path().join("live-repo");
        std::fs::create_dir_all(&via).unwrap();
        std::fs::create_dir_all(&live).unwrap();
        // The shape `csp search "q" ../live-repo` records from inside `via`.
        let recorded = via.join("..").join("live-repo");
        let dir = write_entry(&recorded.to_string_lossy(), &loc(&base));
        std::fs::remove_dir_all(&via).unwrap();

        assert!(std::fs::metadata(&recorded).is_err(), "precondition");
        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(dir.join("manifest.json").exists());
    }

    /// The key a build before #207 gave `source`: the spelling hashed as
    /// written, without resolving symlinks or canonicalizing a git URL.
    fn pre_207_key_dir(source: &str, entry_loc: &CacheLocation) -> PathBuf {
        let json = serde_json::to_string(&CacheKeyPayload {
            source_id: source.to_string(),
            content: vec!["code"],
            git_ref: entry_loc.git_ref.clone(),
        })
        .unwrap();
        let digest = to_hex(&Sha256::digest(json.as_bytes()));
        resolve_index_root(entry_loc).join(&digest[..KEY_LENGTH])
    }

    /// Write `dir/manifest.json` recording `source_id`, `schema` and, unless
    /// `None`, a raw `cacheKey` value.
    fn write_manifest_at(
        dir: &Path,
        source_id: &str,
        schema: u32,
        cache_key: Option<serde_json::Value>,
    ) {
        let mut manifest: serde_json::Value =
            serde_json::from_str(&manifest_json(source_id, &[ContentType::Code])).unwrap();
        manifest["schemaVersion"] = serde_json::json!(schema);
        if let Some(cache_key) = cache_key {
            manifest["cacheKey"] = cache_key;
        }
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    }

    /// The `cacheKey` value the cache write records for `source` and `git_ref`.
    fn key_inputs(source: &str, git_ref: Option<&str>) -> serde_json::Value {
        serde_json::json!({ "source": source_key(source), "ref": git_ref })
    }

    fn removed_names(removed: &[OrphanIndex]) -> Vec<(String, OrphanKind)> {
        removed
            .iter()
            .map(|o| {
                let name = o.path.file_name().unwrap().to_string_lossy().into_owned();
                (name, o.kind)
            })
            .collect()
    }

    fn name_of(dir: &Path) -> String {
        dir.file_name().unwrap().to_string_lossy().into_owned()
    }

    /// #209: a pre-#207 entry for a symlinked source (keyed on the link as
    /// spelled, schema 4, no `cacheKey`) is swept once the source is keyed by
    /// its resolved path; the entry under the current key stays.
    #[cfg(unix)]
    #[test]
    fn orphans_removes_old_key_entry_and_keeps_the_current_one() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let real = tmp.path().join("real-repo");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link-repo");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let link = link.to_string_lossy().into_owned();

        let current = resolve_cache_dir(&link, &[ContentType::Code], &loc(&base));
        let inputs = key_inputs(&link, None);
        write_manifest_at(&current, &link, INDEX_SCHEMA_VERSION, Some(inputs));
        let old = pre_207_key_dir(&link, &loc(&base));
        assert_ne!(name_of(&old), name_of(&current), "precondition");
        write_manifest_at(&old, &link, 4, None);

        let removed = clear_orphan_indexes(&loc(&base)).unwrap();
        assert_eq!(
            removed_names(&removed),
            vec![(name_of(&old), OrphanKind::StaleKey)]
        );
        assert_eq!(removed[0].source_id, link);
        assert!(!old.exists());
        assert!(current.join("manifest.json").exists());
    }

    /// #209: a git entry under a pre-#205 spelling's key is swept; the entry
    /// under the canonical URL's key and one keyed with a recorded `--ref` stay.
    #[test]
    fn orphans_removes_git_entry_under_an_old_spelling_key() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let spelled = "https://GitHub.com/x/y.git/";

        let old = pre_207_key_dir(spelled, &loc(&base));
        write_manifest_at(&old, spelled, 4, None);
        let current = resolve_cache_dir(spelled, &[ContentType::Code], &loc(&base));
        assert_ne!(name_of(&old), name_of(&current), "precondition");
        let inputs = key_inputs(spelled, None);
        write_manifest_at(&current, spelled, INDEX_SCHEMA_VERSION, Some(inputs));
        let mut ref_loc = loc(&base);
        ref_loc.git_ref = Some("v1".to_string());
        let with_ref = resolve_cache_dir(spelled, &[ContentType::Code], &ref_loc);
        let ref_v1 = key_inputs(spelled, Some("v1"));
        write_manifest_at(&with_ref, spelled, INDEX_SCHEMA_VERSION, Some(ref_v1));

        let removed = clear_orphan_indexes(&loc(&base)).unwrap();
        assert_eq!(
            removed_names(&removed),
            vec![(name_of(&old), OrphanKind::StaleKey)]
        );
        assert!(current.join("manifest.json").exists());
        assert!(with_ref.join("manifest.json").exists());
    }

    /// Canonicalizing a git URL twice strips a second `.git`, so the sweep
    /// recomputes a git key from `sourceId`, never from the recorded canonical
    /// source: the current entry for `r.git.git` must stay.
    #[test]
    fn orphans_keeps_current_git_entry_whose_canonical_form_is_not_a_fixed_point() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let spelled = "https://github.com/x/project.git.git";
        assert_ne!(
            source_key(&source_key(spelled)),
            source_key(spelled),
            "precondition"
        );
        let current = resolve_cache_dir(spelled, &[ContentType::Code], &loc(&base));
        let inputs = key_inputs(spelled, None);
        write_manifest_at(&current, spelled, INDEX_SCHEMA_VERSION, Some(inputs));

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(current.join("manifest.json").exists());
    }

    /// An entry whose manifest records its `cacheKey` is judged exactly, at any
    /// schema up to the current one: a renamed copy is swept.
    #[test]
    fn orphans_removes_entry_whose_recorded_key_no_longer_matches() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let live = tmp.path().join("live-repo");
        std::fs::create_dir_all(&live).unwrap();
        let live = live.to_string_lossy().into_owned();
        let renamed = resolve_index_root(&loc(&base)).join("0123456789abcdef0123456789abcdef");
        let inputs = key_inputs(&live, None);
        write_manifest_at(&renamed, &live, INDEX_SCHEMA_VERSION, Some(inputs));

        let removed = clear_orphan_indexes(&loc(&base)).unwrap();
        assert_eq!(
            removed_names(&removed),
            vec![(name_of(&renamed), OrphanKind::StaleKey)]
        );
    }

    /// Doubt keeps an entry: a current-schema entry without `cacheKey` may have
    /// been built with a `--ref`, a newer schema may key differently, and a
    /// malformed `cacheKey` can't be trusted.
    #[test]
    fn orphans_keeps_entries_whose_key_cannot_be_judged() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let live = tmp.path().join("live-repo");
        std::fs::create_dir_all(&live).unwrap();
        let live = live.to_string_lossy().into_owned();
        let mut ref_loc = loc(&base);
        ref_loc.git_ref = Some("main".to_string());
        let unknown_ref = resolve_cache_dir(&live, &[ContentType::Code], &ref_loc);
        write_manifest_at(&unknown_ref, &live, INDEX_SCHEMA_VERSION, None);
        let root = resolve_index_root(&loc(&base));
        let newer = root.join("11111111111111111111111111111111");
        let inputs = key_inputs(&live, None);
        write_manifest_at(&newer, &live, INDEX_SCHEMA_VERSION + 1, Some(inputs));
        // A `cacheKey` missing either member is malformed, never "no ref".
        let mut malformed = Vec::new();
        let resolved = source_key(&live);
        for (name, raw) in [
            (
                "22222222222222222222222222222222",
                serde_json::json!({ "source": resolved, "ref": 7 }),
            ),
            (
                "44444444444444444444444444444444",
                serde_json::json!({ "source": resolved }),
            ),
            (
                "55555555555555555555555555555555",
                serde_json::json!({ "ref": null }),
            ),
            ("66666666666666666666666666666666", serde_json::json!({})),
        ] {
            let dir = root.join(name);
            write_manifest_at(&dir, &live, 4, Some(raw));
            malformed.push(dir);
        }
        let schemaless = root.join("33333333333333333333333333333333");
        write_manifest_at(&schemaless, &live, 4, None);
        let mut raw: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(schemaless.join("manifest.json")).unwrap(),
        )
        .unwrap();
        raw.as_object_mut().unwrap().remove("schemaVersion");
        std::fs::write(schemaless.join("manifest.json"), raw.to_string()).unwrap();

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        for dir in [&unknown_ref, &newer, &schemaless]
            .into_iter()
            .chain(&malformed)
        {
            assert!(dir.join("manifest.json").exists(), "{}", dir.display());
        }
    }

    /// The recorded `cacheKey.source` is the resolved tree, so retargeting the
    /// symlink the entry was built through doesn't make it look stale: a search
    /// of the original tree still reads it.
    #[cfg(unix)]
    #[test]
    fn orphans_keeps_entry_built_through_a_retargeted_symlink() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let repo_a = tmp.path().join("repo-a");
        let repo_b = tmp.path().join("repo-b");
        std::fs::create_dir_all(&repo_a).unwrap();
        std::fs::create_dir_all(&repo_b).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&repo_a, &link).unwrap();
        let link = link.to_string_lossy().into_owned();
        let entry = resolve_cache_dir(&link, &[ContentType::Code], &loc(&base));
        let inputs = key_inputs(&link, None);
        write_manifest_at(&entry, &link, INDEX_SCHEMA_VERSION, Some(inputs));

        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&repo_b, &link).unwrap();
        let repo_a = repo_a.to_string_lossy().into_owned();
        assert_eq!(
            name_of(&entry),
            name_of(&resolve_cache_dir(
                &repo_a,
                &[ContentType::Code],
                &loc(&base)
            )),
            "precondition: the entry is what a search of repo-a reads"
        );

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(entry.join("manifest.json").exists());
    }

    /// An old-schema entry under the key its source still gets is the one the
    /// next load rebuilds in place, so it is not stale.
    #[test]
    fn orphans_keeps_old_schema_entry_under_the_current_key() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let live = tmp.path().join("live-repo");
        std::fs::create_dir_all(&live).unwrap();
        let live = live.to_string_lossy().into_owned();
        let current = resolve_cache_dir(&live, &[ContentType::Code], &loc(&base));
        write_manifest_at(&current, &live, 4, None);

        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
        assert!(current.join("manifest.json").exists());
    }

    #[test]
    fn orphans_reports_nothing_without_index_root() {
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        assert!(clear_orphan_indexes(&loc(&base)).unwrap().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn orphans_refuses_symlinked_index_root() {
        use std::os::unix::fs::symlink;
        let tmp = tempdir().unwrap();
        let base = tmp.path().join(".csp");
        let victim = tmp.path().join("victim");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        symlink(&victim, resolve_index_root(&loc(&base))).unwrap();

        let err = clear_orphan_indexes(&loc(&base)).unwrap_err();
        assert!(err.contains("Refusing to clear unsafe"));
    }
}
