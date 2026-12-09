use super::*;
use crate::init_skill::install_skill;
use crate::{Cli, Command};
use clap::Parser;
use tempfile::tempdir;

fn canonical() -> String {
    format!("{CSP_START}\n{POINTER_LINE}\n{CSP_END}\n")
}

fn user(home: &Path) -> Target {
    Target::User(UserDirs {
        home: home.to_path_buf(),
        xdg_config_home: None,
    })
}

#[test]
fn pointer_creates_missing_file() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("nested/AGENTS.md");
    assert_eq!(write_pointer(&path).unwrap(), PointerOutcome::Created);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), canonical());
}

#[test]
fn pointer_appends_to_existing_file_keeping_its_text() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("CLAUDE.md");
    for original in ["# Rules\n- be nice\n", "# Rules", "# Rules\n\n"] {
        std::fs::write(&path, original).unwrap();
        assert_eq!(write_pointer(&path).unwrap(), PointerOutcome::Appended);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(original), "{text:?}");
        let tail = text[original.len()..].trim_start_matches('\n');
        assert_eq!(tail, canonical(), "{text:?}");
    }
}

#[test]
fn pointer_replaces_noncanonical_block_and_keeps_outside_bytes() {
    let before = "# Top\r\nkeep  this \r\n";
    let after = "\r\n\r\n## Tail\r\n";
    let stale = format!("{CSP_START}\r\n\r\n  {POINTER_LINE}  \r\n{CSP_END}");
    let dir = tempdir().unwrap();
    let path = dir.path().join("AGENTS.md");
    std::fs::write(&path, format!("{before}{stale}{after}")).unwrap();

    assert_eq!(write_pointer(&path).unwrap(), PointerOutcome::Replaced);
    let text = std::fs::read_to_string(&path).unwrap();
    let block = format!("{CSP_START}\r\n{POINTER_LINE}\r\n{CSP_END}");
    assert_eq!(text, format!("{before}{block}{after}"));
}

#[test]
fn pointer_twice_leaves_exactly_one_block() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("AGENTS.md");
    std::fs::write(&path, "intro\n").unwrap();
    write_pointer(&path).unwrap();
    let once = std::fs::read_to_string(&path).unwrap();
    assert_eq!(write_pointer(&path).unwrap(), PointerOutcome::Unchanged);
    let twice = std::fs::read_to_string(&path).unwrap();
    assert_eq!(once, twice);
    assert_eq!(twice.matches(CSP_START).count(), 1);
}

#[test]
fn pointer_leaves_foreign_or_unmatched_markers_alone() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("AGENTS.md");
    for text in [
        format!("a\n{CSP_START}\nmy own csp notes\n{CSP_END}\nb\n"),
        format!("a\n{CSP_START}\nno end marker\n"),
        format!("a\n{CSP_END}\n{CSP_START}\n"),
    ] {
        std::fs::write(&path, &text).unwrap();
        assert_eq!(write_pointer(&path).unwrap(), PointerOutcome::Foreign);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}

#[test]
fn project_pointer_targets_mirror_skill_targets() {
    let project = Target::Project(PathBuf::from("."));
    let paths = |agent| pointer_targets(agent, &project).unwrap();
    assert_eq!(paths(None), [PathBuf::from("AGENTS.md")]);
    assert_eq!(
        paths(Some(Agent::Claude)),
        [PathBuf::from("AGENTS.md"), PathBuf::from("CLAUDE.md")]
    );
}

#[test]
fn user_pointer_targets_follow_upstream_agents() {
    let home = PathBuf::from("/h");
    let dirs = |xdg: Option<&str>| UserDirs {
        home: home.clone(),
        xdg_config_home: xdg.map(PathBuf::from),
    };
    let path = |agent, d| user_instructions_path(agent, &d).unwrap();
    assert_eq!(
        path(Agent::Claude, dirs(None)),
        home.join(".claude/CLAUDE.md")
    );
    assert_eq!(
        path(Agent::Gemini, dirs(None)),
        home.join(".gemini/GEMINI.md")
    );
    assert_eq!(
        path(Agent::Opencode, dirs(None)),
        home.join(".config/opencode/AGENTS.md")
    );
    assert_eq!(
        path(Agent::Opencode, dirs(Some("/x"))),
        PathBuf::from("/x/opencode/AGENTS.md")
    );
    assert_eq!(path(Agent::Grok, dirs(None)), home.join(".grok/AGENTS.md"));
    assert_eq!(path(Agent::Qwen, dirs(None)), home.join(".qwen/QWEN.md"));
    assert_eq!(
        path(Agent::Kilo, dirs(Some("/x"))),
        PathBuf::from("/x/kilo/AGENTS.md")
    );
}

#[test]
fn global_pointer_writes_user_instructions_file() {
    let home = tempdir().unwrap();
    let report = install_skill(Some(Agent::Claude), false, true, &user(home.path())).unwrap();
    let claude_md = home.path().join(".claude/CLAUDE.md");
    assert_eq!(
        report.pointers,
        [(claude_md.clone(), PointerOutcome::Created)]
    );
    assert_eq!(std::fs::read_to_string(claude_md).unwrap(), canonical());
}

#[test]
fn global_pointer_without_agent_errors_and_writes_nothing() {
    let home = tempdir().unwrap();
    let err = install_skill(None, false, true, &user(home.path()))
        .unwrap_err()
        .message;
    assert!(err.contains("--agent"), "{err}");
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn global_pointer_for_agent_without_file_errors_and_writes_nothing() {
    let home = tempdir().unwrap();
    let err = install_skill(Some(Agent::Cursor), false, true, &user(home.path()))
        .unwrap_err()
        .message;
    assert!(err.contains("cursor"), "{err}");
    assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 0);
}

#[test]
fn global_and_pointer_require_skill() {
    for flag in ["--pointer", "--global"] {
        let err = Cli::try_parse_from(["csp", "init", flag]).err().unwrap();
        assert_eq!(err.kind(), clap::error::ErrorKind::MissingRequiredArgument);
    }
    let cli = Cli::try_parse_from(["csp", "init", "--skill", "--global", "--pointer"]).unwrap();
    let Command::Init {
        global, pointer, ..
    } = cli.command
    else {
        panic!("expected the init subcommand");
    };
    assert!(global && pointer);
}

#[test]
fn pointer_failure_keeps_completed_writes_in_the_error() {
    let dir = tempdir().unwrap();
    // A directory named CLAUDE.md cannot be read as a file.
    std::fs::create_dir(dir.path().join("CLAUDE.md")).unwrap();
    let project = Target::Project(dir.path().to_path_buf());
    let err = install_skill(Some(Agent::Claude), false, true, &project).unwrap_err();
    assert!(err.message.contains("CLAUDE.md"), "{}", err.message);
    assert_eq!(err.done.skills.len(), 2);
    assert_eq!(
        err.done.pointers,
        [(PathBuf::from("AGENTS.md"), PointerOutcome::Created)]
    );
}
