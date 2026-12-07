//! `csp init --skill`: install the `csp-search` Agent Skill under the project.
//! Port of upstream semble #316 (`913bdac`) and #322 (`bb746c9`). Unlike
//! upstream, the targets are project-level (under cwd, like the rest of
//! `csp init`) and no pointer line is added to the agent's instructions file.

use std::path::Path;

use crate::Agent;

/// Embedded skill template. Byte-identical to the plugin's
/// `plugins/csp/skills/csp-search/SKILL.md` (guarded by a test below); the
/// copy lives inside the crate because the published crate cannot
/// `include_str!` files outside it.
const SKILL_TEMPLATE: &str = include_str!("agents/skill.md");

/// Cross-agent skills directory (Codex, Cursor, Gemini CLI, Copilot, OpenCode,
/// Pi, ...). Always written.
const SHARED_SKILL_PATH: &str = ".agents/skills/csp-search/SKILL.md";
/// Claude Code's project skills directory. Written only for `--agent claude`.
const CLAUDE_SKILL_PATH: &str = ".claude/skills/csp-search/SKILL.md";

/// Destinations (relative to cwd) of the skill for `agent`. The directory is
/// `csp-search` to match the skill's frontmatter `name`.
fn skill_paths(agent: Option<Agent>) -> Vec<&'static str> {
    let mut paths = vec![SHARED_SKILL_PATH];
    if agent == Some(Agent::Claude) {
        paths.push(CLAUDE_SKILL_PATH);
    }
    paths
}

/// Write the skill to every target under `cwd`. Every target is checked
/// before any is written, so a refusal (some target exists and `force` is
/// unset) leaves nothing half-written. Returns the relative paths written.
pub(crate) fn run_init_skill(
    agent: Option<Agent>,
    force: bool,
    cwd: &Path,
) -> Result<Vec<String>, String> {
    let paths = skill_paths(agent);
    if !force {
        let existing: Vec<&str> = paths
            .iter()
            .copied()
            .filter(|rel| cwd.join(rel).exists())
            .collect();
        if !existing.is_empty() {
            let verb = if existing.len() == 1 {
                "exists"
            } else {
                "exist"
            };
            return Err(format!(
                "{} already {verb}. Run with --force to overwrite.",
                existing.join(", ")
            ));
        }
    }
    for rel in &paths {
        let dest = cwd.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, SKILL_TEMPLATE).map_err(|e| e.to_string())?;
    }
    Ok(paths.into_iter().map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cli, Command};
    use clap::Parser;
    use tempfile::tempdir;

    fn read(dir: &Path, rel: &str) -> String {
        std::fs::read_to_string(dir.join(rel)).unwrap()
    }

    #[test]
    fn init_skill_writes_shared_target_only_by_default() {
        for agent in [None, Some(Agent::Cursor), Some(Agent::Copilot)] {
            let dir = tempdir().unwrap();
            let written = run_init_skill(agent, false, dir.path()).unwrap();
            assert_eq!(written, [SHARED_SKILL_PATH]);
            assert_eq!(read(dir.path(), SHARED_SKILL_PATH), SKILL_TEMPLATE);
            assert!(!dir.path().join(".claude").exists());
        }
    }

    #[test]
    fn init_skill_claude_writes_both_targets() {
        let dir = tempdir().unwrap();
        let written = run_init_skill(Some(Agent::Claude), false, dir.path()).unwrap();
        assert_eq!(written, [SHARED_SKILL_PATH, CLAUDE_SKILL_PATH]);
        for rel in written {
            assert_eq!(read(dir.path(), &rel), SKILL_TEMPLATE);
        }
    }

    #[test]
    fn init_skill_refuses_without_force_and_writes_nothing() {
        let dir = tempdir().unwrap();
        let claude = dir.path().join(CLAUDE_SKILL_PATH);
        std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
        std::fs::write(&claude, "mine").unwrap();

        let err = run_init_skill(Some(Agent::Claude), false, dir.path()).unwrap_err();
        assert!(err.contains(CLAUDE_SKILL_PATH), "{err}");
        assert!(err.contains("--force"), "{err}");
        // The other (absent) target was not written either.
        assert!(!dir.path().join(SHARED_SKILL_PATH).exists());
        assert_eq!(read(dir.path(), CLAUDE_SKILL_PATH), "mine");

        let written = run_init_skill(Some(Agent::Claude), true, dir.path()).unwrap();
        assert_eq!(written, [SHARED_SKILL_PATH, CLAUDE_SKILL_PATH]);
        for rel in written {
            assert_eq!(read(dir.path(), &rel), SKILL_TEMPLATE);
        }
    }

    #[test]
    fn init_skill_flag_parses() {
        let cli = Cli::try_parse_from(["csp", "init", "--skill", "--agent", "claude"]).unwrap();
        let Command::Init {
            agent,
            force,
            skill,
        } = cli.command
        else {
            panic!("expected the init subcommand");
        };
        assert_eq!(agent, Some(Agent::Claude));
        assert!(skill);
        assert!(!force);
    }

    /// Upstream #322: an unquoted `: ` in `description` made the frontmatter
    /// invalid YAML, which skill loaders reject. Line endings are normalized
    /// so a CRLF checkout (Windows `core.autocrlf`) still finds the fences.
    #[test]
    fn skill_frontmatter_parses_as_yaml() {
        let normalized = SKILL_TEMPLATE.replace("\r\n", "\n");
        let body = normalized
            .strip_prefix("---\n")
            .expect("template starts with a frontmatter fence");
        let end = body.find("\n---\n").expect("closing frontmatter fence");
        let meta: serde_norway::Mapping = serde_norway::from_str(&body[..end]).unwrap();
        for key in ["name", "description"] {
            let value = meta
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_else(|| panic!("`{key}` is not a string"));
            assert!(!value.trim().is_empty(), "`{key}` is empty");
        }
        assert_eq!(
            meta.get("name").and_then(|v| v.as_str()),
            Some("csp-search")
        );
    }

    #[test]
    fn skill_template_matches_plugin_copy() {
        let plugin = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/csp/skills/csp-search/SKILL.md");
        let plugin = std::fs::read_to_string(&plugin)
            .unwrap_or_else(|e| panic!("read {}: {e}", plugin.display()));
        assert_eq!(
            plugin, SKILL_TEMPLATE,
            "agents/skill.md drifted from the plugin's csp-search SKILL.md"
        );
    }
}
