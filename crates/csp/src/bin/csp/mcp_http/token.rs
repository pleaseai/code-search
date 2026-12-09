//! Where `csp mcp --http` gets its bearer token (#154): a fixed value from
//! [`TOKEN_ENV`] (or generated at startup), or a file named by
//! [`TOKEN_FILE_ENV`] that is re-read when it changes, so the token can rotate
//! without a restart (the warm model and index cache stay loaded).
//!
//! The file is checked on every request with one `stat`, no watcher thread, so
//! rotation works the same on every platform and needs no signal. A re-read
//! that fails or yields an empty token keeps the last good token (and warns),
//! so a half-written file never locks every client out. There is no overlap
//! window: once the new token loads, the old one gets `401`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use anyhow::{bail, Result};

/// Environment variable holding the bearer token clients must send. An env var
/// rather than a flag, so the token never shows up in another user's `ps`.
pub const TOKEN_ENV: &str = "CSP_MCP_TOKEN";

/// Environment variable naming a file that holds the bearer token (trimmed).
/// The server re-reads it when it changes, so the token rotates in place.
pub const TOKEN_FILE_ENV: &str = "CSP_MCP_TOKEN_FILE";

/// The token the server checks requests against.
#[derive(Clone)]
pub(crate) enum TokenSource {
    /// Fixed for the life of the process.
    Fixed(Arc<str>),
    /// Reloaded from a file whenever its metadata changes.
    File(Arc<FileToken>),
}

impl From<&str> for TokenSource {
    fn from(token: &str) -> Self {
        Self::Fixed(token.into())
    }
}

impl TokenSource {
    /// The token valid for the request being handled now.
    pub(crate) fn current(&self) -> Arc<str> {
        match self {
            Self::Fixed(token) => token.clone(),
            Self::File(file) => file.current(),
        }
    }
}

/// How the token was chosen at startup, for the startup message.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TokenOrigin {
    Env,
    File(PathBuf),
    Generated,
}

/// Resolve the token from the values of [`TOKEN_ENV`] and [`TOKEN_FILE_ENV`].
/// Each counts as unset when empty (or only whitespace). Both set is an error,
/// and so is a token file that can't be read or holds no token. With neither,
/// a fresh random token is generated.
pub(crate) fn resolve_token(
    env_token: Option<String>,
    env_file: Option<String>,
) -> Result<(TokenSource, TokenOrigin)> {
    let env_token = env_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let env_file = env_file.filter(|f| !f.trim().is_empty());
    match (env_token, env_file) {
        (Some(_), Some(_)) => {
            bail!("csp mcp: set either {TOKEN_ENV} or {TOKEN_FILE_ENV}, not both")
        }
        (Some(token), None) => Ok((TokenSource::Fixed(token.into()), TokenOrigin::Env)),
        (None, Some(path)) => {
            let path = PathBuf::from(path);
            let file = FileToken::open(&path)?;
            Ok((TokenSource::File(Arc::new(file)), TokenOrigin::File(path)))
        }
        (None, None) => {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes)
                .map_err(|e| anyhow::anyhow!("csp mcp: cannot generate an auth token: {e}"))?;
            let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            Ok((
                TokenSource::Fixed(token.as_str().into()),
                TokenOrigin::Generated,
            ))
        }
    }
}

/// A token file and the last good token read from it.
pub(crate) struct FileToken {
    path: PathBuf,
    state: Mutex<FileState>,
}

struct FileState {
    token: Arc<str>,
    /// Metadata of the file version `token` was read from. A request re-reads
    /// the file whenever its metadata differs, so a failed read is retried on
    /// the next request (a `chmod` that fixes it changes none of the stamp).
    loaded: Stamp,
    /// The failure last warned about — a failed `stat` (`None`) or a failed
    /// read of one file version — so a broken file warns once, not on every
    /// request.
    warned: Option<Option<Stamp>>,
}

/// What a rewrite changes: modification time, size, and (on Unix) the inode,
/// which a rename into place always replaces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    ino: u64,
}

impl Stamp {
    fn of(path: &Path) -> std::io::Result<Self> {
        let meta = std::fs::metadata(path)?;
        #[cfg(unix)]
        let ino = std::os::unix::fs::MetadataExt::ino(&meta);
        #[cfg(not(unix))]
        let ino = 0;
        Ok(Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            ino,
        })
    }
}

impl FileToken {
    /// Read the token file at startup; missing, unreadable, or empty is an error.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let fail = |e: &dyn std::fmt::Display| {
            anyhow::anyhow!(
                "csp mcp: cannot read {TOKEN_FILE_ENV} {}: {e}",
                path.display()
            )
        };
        let stamp = Stamp::of(path).map_err(|e| fail(&e))?;
        let token = read_token(path).map_err(|e| fail(&e))?;
        Ok(Self {
            path: path.to_path_buf(),
            state: Mutex::new(FileState {
                token,
                loaded: stamp,
                warned: None,
            }),
        })
    }

    /// The current token, re-reading the file first if it changed since the
    /// last look. A failed or empty re-read keeps the last good token.
    pub(crate) fn current(&self) -> Arc<str> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let stamp = match Stamp::of(&self.path) {
            Ok(stamp) => stamp,
            Err(e) => {
                if state.warned != Some(None) {
                    state.warned = Some(None);
                    eprintln!(
                        "csp mcp: warning: cannot read {TOKEN_FILE_ENV} {}: {e}; keeping the previous token",
                        self.path.display()
                    );
                }
                return state.token.clone();
            }
        };
        if state.loaded == stamp {
            return state.token.clone();
        }
        match read_token(&self.path) {
            Ok(token) => {
                if token != state.token {
                    eprintln!(
                        "csp mcp: reloaded the bearer token from {}",
                        self.path.display()
                    );
                }
                state.token = token;
                state.loaded = stamp;
                state.warned = None;
            }
            Err(e) => {
                if state.warned != Some(Some(stamp)) {
                    state.warned = Some(Some(stamp));
                    eprintln!(
                        "csp mcp: warning: {TOKEN_FILE_ENV} {}: {e:#}; keeping the previous token",
                        self.path.display()
                    );
                }
            }
        }
        state.token.clone()
    }
}

/// The trimmed token in `path`; an empty file is an error.
fn read_token(path: &Path) -> Result<Arc<str>> {
    let text = std::fs::read_to_string(path)?;
    let token = text.trim();
    if token.is_empty() {
        bail!("the file holds no token");
    }
    Ok(token.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Replace `path` the way the docs recommend: write a temp file next to
    /// it, then rename it into place.
    fn rotate(path: &Path, contents: &str) {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, contents).unwrap();
        std::fs::rename(&tmp, path).unwrap();
    }

    #[test]
    fn token_comes_from_env_or_is_generated() {
        let (source, origin) = resolve_token(Some("  secret \n".into()), None).unwrap();
        assert_eq!(&*source.current(), "secret");
        assert_eq!(origin, TokenOrigin::Env);

        let (generated, origin) = resolve_token(Some("   ".into()), Some(String::new())).unwrap();
        assert_eq!(origin, TokenOrigin::Generated);
        let generated = generated.current();
        assert_eq!(generated.len(), 64);
        assert!(generated.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(resolve_token(None, None).unwrap().0.current(), generated);
    }

    #[test]
    fn setting_both_token_env_vars_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "from-file").unwrap();
        let err = resolve_token(
            Some("from-env".into()),
            Some(path.to_string_lossy().into_owned()),
        )
        .err()
        .expect("both set must fail");
        assert!(err.to_string().contains("not both"), "{err:#}");
    }

    #[test]
    fn token_file_is_trimmed_and_must_exist_and_be_non_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        let file = || Some(path.to_string_lossy().into_owned());

        let err = resolve_token(None, file()).err().expect("missing file");
        assert!(format!("{err:#}").contains(TOKEN_FILE_ENV), "{err:#}");

        std::fs::write(&path, " \n").unwrap();
        let err = resolve_token(None, file()).err().expect("empty file");
        assert!(format!("{err:#}").contains("holds no token"), "{err:#}");

        std::fs::write(&path, "  file-token\n").unwrap();
        let (source, origin) = resolve_token(None, file()).unwrap();
        assert_eq!(&*source.current(), "file-token");
        assert_eq!(origin, TokenOrigin::File(path.clone()));
    }

    #[test]
    fn a_rewritten_token_file_reloads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "old-token\n").unwrap();
        let file = FileToken::open(&path).unwrap();
        assert_eq!(&*file.current(), "old-token");

        // Same length, so only the inode (or mtime) tells the versions apart.
        rotate(&path, "new-token\n");
        assert_eq!(&*file.current(), "new-token");
    }

    #[test]
    fn a_broken_rewrite_keeps_the_last_good_token() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "good-token").unwrap();
        let file = FileToken::open(&path).unwrap();

        rotate(&path, "  \n");
        assert_eq!(&*file.current(), "good-token", "empty rewrite");

        std::fs::remove_file(&path).unwrap();
        assert_eq!(&*file.current(), "good-token", "file removed");

        rotate(&path, "next-token");
        assert_eq!(&*file.current(), "next-token", "a later good write loads");
    }

    /// A rotated file that can't be read yet loads once it becomes readable,
    /// even though fixing its mode changes none of the metadata compared.
    #[cfg(unix)]
    #[test]
    fn a_failed_read_is_retried_when_the_file_becomes_readable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("token");
        std::fs::write(&path, "old-token").unwrap();
        let file = FileToken::open(&path).unwrap();

        let tmp = dir.path().join("token.tmp");
        std::fs::write(&tmp, "new-token").unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o000)).unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        if std::fs::read(&path).is_err() {
            // (Root reads a mode-000 file anyway; then there is no failure.)
            assert_eq!(&*file.current(), "old-token", "unreadable rewrite");
            assert_eq!(&*file.current(), "old-token", "still unreadable");
        }

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(&*file.current(), "new-token");
    }
}
