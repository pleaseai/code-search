//! `init` subcommand body (sub-agent file) and the per-[`Agent`] embedded
//! templates. The `--skill` variant lives in `init_skill.rs`, its
//! `--pointer` block in `init_pointer.rs`.

use std::path::{Path, PathBuf};

use crate::init_pointer::PointerOutcome;
use crate::init_skill::{install_skill, InstallError, InstallReport, Target, UserDirs};
use crate::{Agent, EXIT_FAILURE, EXIT_SUCCESS};

/// Parsed `csp init` flags.
pub(crate) struct InitArgs {
    pub agent: Option<Agent>,
    pub force: bool,
    pub skill: bool,
    pub global: bool,
    pub pointer: bool,
}

/// Run `csp init` and print what it wrote. Returns the process exit code.
pub(crate) fn dispatch_init(args: InitArgs) -> u8 {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let result = if args.skill {
        let target = if args.global {
            UserDirs::from_env().map(Target::User)
        } else {
            Ok(Target::Project(cwd))
        };
        target
            .map_err(InstallError::from)
            .and_then(|t| install_skill(args.agent, args.force, args.pointer, &t))
    } else {
        run_init(args.agent.unwrap_or(Agent::Claude), args.force, &cwd)
            .map(|rel| InstallReport {
                skills: vec![PathBuf::from(rel)],
                pointers: Vec::new(),
            })
            .map_err(InstallError::from)
    };
    match result {
        Ok(report) => {
            print_report(&report);
            EXIT_SUCCESS
        }
        Err(e) => {
            print_report(&e.done);
            eprintln!("{}", e.message);
            EXIT_FAILURE
        }
    }
}

fn print_report(report: &InstallReport) {
    for path in &report.skills {
        println!("Created {}", path.display());
    }
    for (path, outcome) in &report.pointers {
        let path = path.display();
        match outcome {
            PointerOutcome::Created => println!("Created {path} with the csp-search pointer"),
            PointerOutcome::Appended => println!("Added the csp-search pointer to {path}"),
            PointerOutcome::Replaced => println!("Updated the csp-search pointer in {path}"),
            PointerOutcome::Unchanged => println!("{path} already has the csp-search pointer"),
            PointerOutcome::Foreign => eprintln!(
                "warning: {path} has <!-- CSP_START --> / <!-- CSP_END --> markers that do not hold the csp-search pointer; left it unchanged."
            ),
        }
    }
}

impl Agent {
    pub(crate) fn slug(self) -> &'static str {
        match self {
            Agent::Antigravity => "antigravity",
            Agent::Claude => "claude",
            Agent::Commandcode => "commandcode",
            Agent::Copilot => "copilot",
            Agent::Cursor => "cursor",
            Agent::Gemini => "gemini",
            Agent::Grok => "grok",
            Agent::Kilo => "kilo",
            Agent::Kiro => "kiro",
            Agent::Opencode => "opencode",
            Agent::Pi => "pi",
            Agent::Qwen => "qwen",
            Agent::Reasonix => "reasonix",
        }
    }

    /// Destination (relative to cwd) of the written sub-agent file.
    fn agent_path(self) -> String {
        let base = if self == Agent::Copilot {
            ".github".to_string()
        } else {
            format!(".{}", self.slug())
        };
        format!("{base}/agents/csp-search.md")
    }

    /// Embedded sub-agent template for this agent.
    fn template(self) -> &'static str {
        match self {
            Agent::Antigravity => include_str!("agents/antigravity.md"),
            Agent::Claude => include_str!("agents/claude.md"),
            Agent::Commandcode => include_str!("agents/commandcode.md"),
            Agent::Copilot => include_str!("agents/copilot.md"),
            Agent::Cursor => include_str!("agents/cursor.md"),
            Agent::Gemini => include_str!("agents/gemini.md"),
            Agent::Grok => include_str!("agents/grok.md"),
            Agent::Kilo => include_str!("agents/kilo.md"),
            Agent::Kiro => include_str!("agents/kiro.md"),
            Agent::Opencode => include_str!("agents/opencode.md"),
            Agent::Pi => include_str!("agents/pi.md"),
            Agent::Qwen => include_str!("agents/qwen.md"),
            Agent::Reasonix => include_str!("agents/reasonix.md"),
        }
    }
}

/// Write the agent sub-agent file under `cwd`. Returns the relative path written.
pub(crate) fn run_init(agent: Agent, force: bool, cwd: &Path) -> Result<String, String> {
    let rel = agent.agent_path();
    let dest = cwd.join(&rel);
    if dest.exists() && !force {
        return Err(format!(
            "{rel} already exists. Run with --force to overwrite."
        ));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&dest, agent.template()).map_err(|e| e.to_string())?;
    Ok(rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::ValueEnum;
    use tempfile::tempdir;

    #[test]
    fn agent_path_uses_github_for_copilot() {
        assert_eq!(Agent::Copilot.agent_path(), ".github/agents/csp-search.md");
        assert_eq!(Agent::Claude.agent_path(), ".claude/agents/csp-search.md");
    }

    #[test]
    fn init_writes_grok_qwen_and_kilo_agents() {
        let dir = tempdir().unwrap();
        for (agent, rel, frontmatter) in [
            (
                Agent::Grok,
                ".grok/agents/csp-search.md",
                "read_file for any",
            ),
            (
                Agent::Qwen,
                ".qwen/agents/csp-search.md",
                "  - run_shell_command\n",
            ),
            (
                Agent::Kilo,
                ".kilo/agents/csp-search.md",
                "mode: subagent\n",
            ),
        ] {
            assert_eq!(run_init(agent, false, dir.path()).unwrap(), rel);
            let written = std::fs::read_to_string(dir.path().join(rel)).unwrap();
            assert_eq!(written, agent.template());
            let written = written.replace("\r\n", "\n");
            assert!(written.starts_with("---\nname: csp-search\n"), "{rel}");
            assert!(written.contains(frontmatter), "{rel}");
        }
    }

    #[test]
    fn init_writes_opencode_agent_denying_builtin_search() {
        // Upstream's opencode.md permission block: the sub-agent searches
        // through the CLI, not opencode's glob/grep tools.
        let dir = tempdir().unwrap();
        let rel = run_init(Agent::Opencode, false, dir.path()).unwrap();
        assert_eq!(rel, ".opencode/agents/csp-search.md");
        let written = std::fs::read_to_string(dir.path().join(rel))
            .unwrap()
            .replace("\r\n", "\n");
        assert!(written.contains(
            "permission:\n  bash: allow\n  read: allow\n  glob: deny\n  grep: deny\n---\n"
        ));
    }

    #[test]
    fn init_writes_then_guards_overwrite() {
        let dir = tempdir().unwrap();
        let rel = run_init(Agent::Claude, false, dir.path()).unwrap();
        assert_eq!(rel, ".claude/agents/csp-search.md");
        let written = dir.path().join(&rel);
        assert!(written.exists());
        assert!(!std::fs::read_to_string(&written).unwrap().is_empty());

        let err = run_init(Agent::Claude, false, dir.path()).unwrap_err();
        assert!(err.contains("already exists"));
        assert!(run_init(Agent::Claude, true, dir.path()).is_ok());
    }

    /// A template's body: everything after its YAML frontmatter, with CRLF
    /// normalized (a Windows checkout may convert the templates).
    fn body(template: &str) -> String {
        let normalized = template.replace("\r\n", "\n");
        let rest = normalized
            .strip_prefix("---\n")
            .expect("template has frontmatter");
        let end = rest.find("\n---\n").expect("frontmatter is closed");
        rest[end + "\n---\n".len()..].to_string()
    }

    // Drift guards (#124). The sub-agent body is shared: every agent template
    // carries claude.md's body, the skill template carries it under its own
    // title, and the plugin copies mirror the templates (the plugin SKILL.md
    // is checked by `init_skill::tests::skill_template_matches_plugin_copy`).

    #[test]
    fn agent_templates_share_one_body() {
        let shared = body(Agent::Claude.template());
        for agent in Agent::value_variants() {
            assert_eq!(
                body(agent.template()),
                shared,
                "agents/{}.md body drifted from agents/claude.md",
                agent.slug()
            );
        }
    }

    #[test]
    fn skill_template_carries_the_agent_body() {
        // The skill adds a `# csp code search` title, which moves its section
        // headings up one level (`## Workflow` vs the agents' `### Workflow`).
        let skill = body(crate::init_skill::SKILL_TEMPLATE)
            .replacen("# csp code search\n\n", "", 1)
            .replace("\n## ", "\n### ");
        assert_eq!(
            skill,
            body(Agent::Claude.template()),
            "agents/skill.md body drifted from agents/claude.md"
        );
    }

    #[test]
    fn plugin_agent_copy_matches_claude_template() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/csp/agents/csp-search.md");
        // Absent outside the repository (e.g. a crates.io source package).
        let Ok(plugin) = std::fs::read_to_string(&path) else {
            eprintln!("skipping: {} not found", path.display());
            return;
        };
        assert_eq!(
            plugin,
            Agent::Claude.template(),
            "plugins/csp/agents/csp-search.md drifted from agents/claude.md"
        );
    }

    #[test]
    fn agent_templates_match_cli_output_and_auto_cache() {
        for agent in Agent::value_variants() {
            let t = agent.template();
            assert!(t.contains("file_path"), "{} lacks file_path", agent.slug());
            assert!(
                t.contains("start_line"),
                "{} lacks start_line",
                agent.slug()
            );
            assert!(!t.contains("filePath"), "{} has filePath", agent.slug());
            assert!(
                !t.contains("not automatically updated"),
                "{} has stale index guidance",
                agent.slug()
            );
        }
    }
}
