//! `csp init --skill`: install the `csp-search` Agent Skill under the project,
//! or with `--global` under the home directory. Port of upstream semble #316
//! (`913bdac`) and #322 (`bb746c9`). The instructions-file pointer (upstream
//! adds it unconditionally) is opt-in via `--pointer`; see `init_pointer.rs`.

use std::path::{Path, PathBuf};

use crate::init_pointer::{pointer_targets, write_pointer, PointerOutcome};
use crate::Agent;

/// Embedded skill template. Byte-identical to the plugin's
/// `plugins/csp/skills/csp-search/SKILL.md` (guarded by a test below); the
/// copy lives inside the crate because the published crate cannot
/// `include_str!` files outside it.
pub(crate) const SKILL_TEMPLATE: &str = include_str!("agents/skill.md");

/// Cross-agent skills directory (Codex, Cursor, Gemini CLI, Copilot, OpenCode,
/// Pi, ...). Always written.
const SHARED_SKILL_PATH: &str = ".agents/skills/csp-search/SKILL.md";
/// Claude Code's project skills directory. Written only for `--agent claude`.
const CLAUDE_SKILL_PATH: &str = ".claude/skills/csp-search/SKILL.md";

/// The user's home and XDG config directories, injected so tests never touch
/// the real `~`.
#[derive(Debug, Clone)]
pub(crate) struct UserDirs {
    pub home: PathBuf,
    pub xdg_config_home: Option<PathBuf>,
}

impl UserDirs {
    /// `$HOME` (or `%USERPROFILE%`) and a non-empty `$XDG_CONFIG_HOME`.
    pub(crate) fn from_env() -> Result<Self, String> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|h| !h.is_empty())
            .ok_or("--global needs a home directory, but HOME is not set.")?;
        let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|x| !x.is_empty())
            .map(PathBuf::from);
        Ok(Self {
            home: PathBuf::from(home),
            xdg_config_home,
        })
    }

    /// `$XDG_CONFIG_HOME`, defaulting to `~/.config`.
    pub(crate) fn xdg_config_dir(&self) -> PathBuf {
        self.xdg_config_home
            .clone()
            .unwrap_or_else(|| self.home.join(".config"))
    }
}

/// Where `csp init --skill` installs: under the project (cwd) or, with
/// `--global`, under the user's home directory.
pub(crate) enum Target {
    Project(PathBuf),
    User(UserDirs),
}

impl Target {
    /// The file a display path names. Project paths are relative to cwd;
    /// user paths are already rooted at the home (or XDG) directory, so they
    /// are used as is — joining them again would double a relative `HOME`.
    pub(crate) fn resolve(&self, display: &Path) -> PathBuf {
        match self {
            Target::Project(cwd) => cwd.join(display),
            Target::User(_) => display.to_path_buf(),
        }
    }

    /// How a written file is reported: relative to cwd for the project,
    /// absolute for `--global`.
    fn display(&self, rel: &str) -> PathBuf {
        match self {
            Target::Project(_) => PathBuf::from(rel),
            Target::User(dirs) => dirs.home.join(rel),
        }
    }
}

/// What [`install_skill`] wrote, as display paths.
#[derive(Debug, Default)]
pub(crate) struct InstallReport {
    pub skills: Vec<PathBuf>,
    pub pointers: Vec<(PathBuf, PointerOutcome)>,
}

/// An [`install_skill`] failure, with the writes completed before it so the
/// caller can still report them.
#[derive(Debug)]
pub(crate) struct InstallError {
    pub done: InstallReport,
    pub message: String,
}

impl From<String> for InstallError {
    fn from(message: String) -> Self {
        Self {
            done: InstallReport::default(),
            message,
        }
    }
}

/// Install the skill at `target` and, with `pointer`, add the pointer block
/// to the instructions file(s). Pointer targets are resolved first, so an
/// unsupported `--global --pointer` request writes nothing.
pub(crate) fn install_skill(
    agent: Option<Agent>,
    force: bool,
    pointer: bool,
    target: &Target,
) -> Result<InstallReport, InstallError> {
    let pointer_paths = if pointer {
        pointer_targets(agent, target)?
    } else {
        Vec::new()
    };
    let written = run_init_skill(agent, force, target)?;
    let mut done = InstallReport {
        skills: written.into_iter().map(PathBuf::from).collect(),
        pointers: Vec::new(),
    };
    for path in pointer_paths {
        match write_pointer(&target.resolve(&path)) {
            Ok(outcome) => done.pointers.push((path, outcome)),
            Err(message) => return Err(InstallError { done, message }),
        }
    }
    Ok(done)
}

/// Destinations (relative to cwd, or to the home directory for `--global`) of
/// the skill for `agent`. The directory is
/// `csp-search` to match the skill's frontmatter `name`.
fn skill_paths(agent: Option<Agent>) -> Vec<&'static str> {
    let mut paths = vec![SHARED_SKILL_PATH];
    if agent == Some(Agent::Claude) {
        paths.push(CLAUDE_SKILL_PATH);
    }
    paths
}

/// Write the skill to every target under `target`. Every target is checked
/// before any is written, so a refusal (some target exists and `force` is
/// unset) leaves nothing half-written. Returns the display paths written
/// (relative for the project, absolute for `--global`).
pub(crate) fn run_init_skill(
    agent: Option<Agent>,
    force: bool,
    target: &Target,
) -> Result<Vec<String>, String> {
    let paths: Vec<PathBuf> = skill_paths(agent)
        .into_iter()
        .map(|rel| target.display(rel))
        .collect();
    if !force {
        let existing: Vec<String> = paths
            .iter()
            .filter(|p| target.resolve(p).exists())
            .map(|p| p.display().to_string())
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
    for path in &paths {
        let dest = target.resolve(path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, SKILL_TEMPLATE).map_err(|e| e.to_string())?;
    }
    Ok(paths.iter().map(|p| p.display().to_string()).collect())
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
            let written = run_init_skill(agent, false, &project(dir.path())).unwrap();
            assert_eq!(written, [SHARED_SKILL_PATH]);
            assert_eq!(read(dir.path(), SHARED_SKILL_PATH), SKILL_TEMPLATE);
            assert!(!dir.path().join(".claude").exists());
        }
    }

    #[test]
    fn init_skill_claude_writes_both_targets() {
        let dir = tempdir().unwrap();
        let written = run_init_skill(Some(Agent::Claude), false, &project(dir.path())).unwrap();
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

        let err = run_init_skill(Some(Agent::Claude), false, &project(dir.path())).unwrap_err();
        assert!(err.contains(CLAUDE_SKILL_PATH), "{err}");
        assert!(err.contains("--force"), "{err}");
        // The other (absent) target was not written either.
        assert!(!dir.path().join(SHARED_SKILL_PATH).exists());
        assert_eq!(read(dir.path(), CLAUDE_SKILL_PATH), "mine");

        let written = run_init_skill(Some(Agent::Claude), true, &project(dir.path())).unwrap();
        assert_eq!(written, [SHARED_SKILL_PATH, CLAUDE_SKILL_PATH]);
        for rel in written {
            assert_eq!(read(dir.path(), &rel), SKILL_TEMPLATE);
        }
    }

    fn project(cwd: &Path) -> Target {
        Target::Project(cwd.to_path_buf())
    }

    fn user(home: &Path) -> Target {
        Target::User(UserDirs {
            home: home.to_path_buf(),
            xdg_config_home: None,
        })
    }

    #[test]
    fn global_skill_writes_both_target_sets_under_home() {
        let home = tempdir().unwrap();
        let shared = install_skill(None, false, false, &user(home.path())).unwrap();
        assert_eq!(shared.skills, [home.path().join(SHARED_SKILL_PATH)]);

        let home = tempdir().unwrap();
        let claude = install_skill(Some(Agent::Claude), false, false, &user(home.path())).unwrap();
        let expected = [SHARED_SKILL_PATH, CLAUDE_SKILL_PATH].map(|rel| home.path().join(rel));
        assert_eq!(claude.skills, expected);
        for path in &claude.skills {
            assert!(path.is_absolute());
            assert_eq!(std::fs::read_to_string(path).unwrap(), SKILL_TEMPLATE);
        }
        assert!(claude.pointers.is_empty());
    }

    #[test]
    fn global_skill_refuses_overwrite_without_force() {
        let home = tempdir().unwrap();
        let shared = home.path().join(SHARED_SKILL_PATH);
        std::fs::create_dir_all(shared.parent().unwrap()).unwrap();
        std::fs::write(&shared, "mine").unwrap();

        let err = install_skill(Some(Agent::Claude), false, true, &user(home.path()))
            .unwrap_err()
            .message;
        assert!(err.contains("--force"), "{err}");
        assert!(err.contains(&shared.display().to_string()), "{err}");
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), "mine");
        assert!(!home.path().join(".claude").exists());

        install_skill(Some(Agent::Claude), true, false, &user(home.path())).unwrap();
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), SKILL_TEMPLATE);
    }

    #[test]
    fn user_paths_are_not_joined_onto_a_relative_home_again() {
        let target = user(Path::new("rel-home"));
        let display = target.display(SHARED_SKILL_PATH);
        assert_eq!(display, Path::new("rel-home").join(SHARED_SKILL_PATH));
        assert_eq!(target.resolve(&display), display);
    }

    #[test]
    fn init_skill_flag_parses() {
        let cli = Cli::try_parse_from(["csp", "init", "--skill", "--agent", "claude"]).unwrap();
        let Command::Init {
            agent,
            force,
            skill,
            ..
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

    /// Reads a repository file a drift test compares against. `None` when it
    /// is absent, as outside the repository (e.g. a crates.io source
    /// package); any other read error fails the test.
    fn read_repo_file(path: &Path) -> Option<String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping: {} not found", path.display());
                None
            }
            Err(e) => panic!("read {}: {e}", path.display()),
        }
    }

    #[test]
    fn read_repo_file_skips_a_missing_file() {
        let dir = tempdir().unwrap();
        assert_eq!(read_repo_file(&dir.path().join("missing.md")), None);
    }

    #[test]
    #[should_panic(expected = "read ")]
    fn read_repo_file_fails_on_other_read_errors() {
        let dir = tempdir().unwrap();
        read_repo_file(dir.path());
    }

    #[test]
    fn skill_template_matches_plugin_copy() {
        let plugin = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/csp/skills/csp-search/SKILL.md");
        let Some(plugin) = read_repo_file(&plugin) else {
            return;
        };
        assert_eq!(
            plugin, SKILL_TEMPLATE,
            "agents/skill.md drifted from the plugin's csp-search SKILL.md"
        );
    }
}
