//! Diagnostics printed while indexing.

use crate::indexing::files::MAX_FILE_BYTES_ENV;

/// A repository-controlled path rendered for a stderr diagnostic, with control
/// characters (ANSI escapes, newlines) escaped so a hostile file name in a
/// cloned repo cannot rewrite the terminal or forge diagnostic lines.
pub(super) fn escape_control(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// The warning for files skipped for exceeding `max_file_bytes` — the count
/// plus the first five paths — or `None` when nothing was skipped. Port of
/// upstream `_warn_skipped_large` (semble #252): a silent skip left unexplained
/// gaps in results. `from_env` selects the hint: the env var when the limit
/// was resolved from it, else the `max_file_bytes` option the caller pinned.
pub(crate) fn skipped_large_warning(
    skipped: &[String],
    max_file_bytes: u64,
    from_env: bool,
) -> Option<String> {
    if skipped.is_empty() {
        return None;
    }
    let shown: Vec<String> = skipped.iter().take(5).map(|p| escape_control(p)).collect();
    let knob = if from_env {
        MAX_FILE_BYTES_ENV
    } else {
        "max_file_bytes"
    };
    Some(format!(
        "Skipped {} file(s) exceeding the maximum file size of {} bytes \
         (raise {} to include them): {}{}",
        skipped.len(),
        max_file_bytes,
        knob,
        shown.join(", "),
        if skipped.len() > 5 { " ..." } else { "" },
    ))
}
