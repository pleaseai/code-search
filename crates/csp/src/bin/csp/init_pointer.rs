//! `csp init --skill --pointer`: add a marked one-line pointer to the
//! csp-search skill in the agent's instructions file. Port of upstream semble
//! #316 (`replace_or_append_marked` / `SKILL_POINTER`), opt-in here because it
//! edits a file the user owns. Text outside the markers is never changed.

use std::path::{Path, PathBuf};

use crate::init_skill::{Target, UserDirs};
use crate::Agent;

pub(crate) const CSP_START: &str = "<!-- CSP_START -->";
pub(crate) const CSP_END: &str = "<!-- CSP_END -->";
pub(crate) const POINTER_LINE: &str =
    "Use the `csp-search` skill for code search instead of Grep or Glob.";

/// What [`write_pointer`] did to one instructions file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PointerOutcome {
    /// The file did not exist; it now holds only the pointer block.
    Created,
    /// The pointer block was appended after the existing text.
    Appended,
    /// A pointer block in a non-canonical form was rewritten in place.
    Replaced,
    /// The canonical pointer block is already there.
    Unchanged,
    /// The markers hold something other than the pointer, or are unmatched;
    /// the file was left alone.
    Foreign,
}

/// Instructions files (display paths) that get the pointer. Project scope
/// mirrors the skill targets: `AGENTS.md`, plus `CLAUDE.md` with
/// `--agent claude`. User scope is the agent's user-level file.
pub(crate) fn pointer_targets(
    agent: Option<Agent>,
    target: &Target,
) -> Result<Vec<PathBuf>, String> {
    match target {
        Target::Project(_) => {
            let mut paths = vec![PathBuf::from("AGENTS.md")];
            if agent == Some(Agent::Claude) {
                paths.push(PathBuf::from("CLAUDE.md"));
            }
            Ok(paths)
        }
        Target::User(dirs) => {
            let agent = agent.ok_or(
                "--global --pointer needs --agent: the user-level instructions file differs per agent.",
            )?;
            user_instructions_path(agent, dirs).map(|p| vec![p]).ok_or_else(|| {
                format!(
                    "{} has no user-level instructions file, so --global --pointer cannot add the pointer. Drop --pointer, or run without --global to use the project's AGENTS.md.",
                    agent.slug()
                )
            })
        }
    }
}

/// Upstream `agents.py` `instructions_path`, limited to csp's agents. Kiro's
/// steering file is renamed `csp.md` (upstream: `semble.md`).
fn user_instructions_path(agent: Agent, dirs: &UserDirs) -> Option<PathBuf> {
    let home = &dirs.home;
    match agent {
        Agent::Claude => Some(home.join(".claude/CLAUDE.md")),
        Agent::Gemini | Agent::Antigravity => Some(home.join(".gemini/GEMINI.md")),
        Agent::Commandcode => Some(home.join(".commandcode/AGENTS.md")),
        Agent::Kiro => Some(home.join(".kiro/steering/csp.md")),
        Agent::Grok => Some(home.join(".grok/AGENTS.md")),
        Agent::Kilo => Some(dirs.xdg_config_dir().join("kilo/AGENTS.md")),
        Agent::Opencode => Some(dirs.xdg_config_dir().join("opencode/AGENTS.md")),
        Agent::Qwen => Some(home.join(".qwen/QWEN.md")),
        Agent::Reasonix => Some(home.join(".config/reasonix/REASONIX.md")),
        // Cursor's instructions are project-local .mdc rules; Copilot and Pi
        // have no user-level instructions file upstream either.
        Agent::Copilot | Agent::Cursor | Agent::Pi => None,
    }
}

/// Add the pointer block to `path` (creating it and its parents if needed).
/// Idempotent: a second run reports [`PointerOutcome::Unchanged`].
pub(crate) fn write_pointer(path: &Path) -> Result<PointerOutcome, String> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let (updated, outcome) = plan_pointer(existing.as_deref());
    if let Some(text) = updated {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(outcome)
}

/// Pure core of [`write_pointer`]: the new file text (`None` = leave the file
/// alone) and the outcome. Matches the file's line ending (CRLF or LF).
fn plan_pointer(existing: Option<&str>) -> (Option<String>, PointerOutcome) {
    let Some(text) = existing else {
        return (Some(block("\n") + "\n"), PointerOutcome::Created);
    };
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let start = text.find(CSP_START);
    let end = start.and_then(|s| text[s..].find(CSP_END).map(|e| s + e));
    match (start, end) {
        (None, None) if !text.contains(CSP_END) => {
            (Some(append(text, nl)), PointerOutcome::Appended)
        }
        (Some(s), Some(e)) => replace(text, s, e + CSP_END.len(), nl),
        _ => (None, PointerOutcome::Foreign),
    }
}

/// The marked block without a trailing newline.
fn block(nl: &str) -> String {
    format!("{CSP_START}{nl}{POINTER_LINE}{nl}{CSP_END}")
}

/// `text` plus a blank line (unless it already ends with one) and the block.
fn append(text: &str, nl: &str) -> String {
    let blank = format!("{nl}{nl}");
    let separator = if text.is_empty() || text.ends_with(&blank) {
        ""
    } else if text.ends_with(nl) {
        nl
    } else {
        &blank
    };
    format!("{text}{separator}{}{nl}", block(nl))
}

/// Rewrite the marked span `text[start..end]` to the canonical block, but
/// only when it already holds the pointer; anything else is foreign.
fn replace(text: &str, start: usize, end: usize, nl: &str) -> (Option<String>, PointerOutcome) {
    let inner = &text[start + CSP_START.len()..end - CSP_END.len()];
    if inner.trim() != POINTER_LINE {
        return (None, PointerOutcome::Foreign);
    }
    let canonical = block(nl);
    if text[start..end] == canonical {
        return (None, PointerOutcome::Unchanged);
    }
    let updated = format!("{}{canonical}{}", &text[..start], &text[end..]);
    (Some(updated), PointerOutcome::Replaced)
}

#[cfg(test)]
#[path = "init_pointer_tests.rs"]
mod tests;
