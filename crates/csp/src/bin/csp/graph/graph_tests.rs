use std::fs;
use std::path::Path;

use csp::indexing::index::LoadOptions;
use csp::mcp::{def_tool, impact_tool, neighbors_tool, DiskLoadOrBuild, IndexCache};
use tempfile::tempdir;

use super::*;
use crate::{dispatch, Cli, Command};
use clap::Parser;

/// `lib.py::parse` is called by `app.py::main`, which `test_app.py` tests.
fn sample_repo() -> tempfile::TempDir {
    let dir = tempdir().unwrap();
    let write = |name: &str, body: &str| fs::write(dir.path().join(name), body).unwrap();
    write("lib.py", "def parse(text):\n    return text\n");
    write(
        "app.py",
        "from lib import parse\n\n\ndef main(text):\n    return parse(text)\n",
    );
    write(
        "test_app.py",
        "from app import main\n\n\ndef test_main():\n    assert main('x')\n",
    );
    dir
}

fn built(dir: &Path) -> CspIndex {
    CspIndex::from_path(dir, &LoadOptions::default()).unwrap()
}

fn parse(args: &[&str]) -> Result<Command, clap::Error> {
    let mut argv = vec!["csp"];
    argv.extend_from_slice(args);
    Cli::try_parse_from(argv).map(|c| c.command)
}

#[test]
fn clap_parses_each_subcommand() {
    assert!(matches!(
        parse(&["def", "parse", "."]),
        Ok(Command::Def { .. })
    ));
    assert!(matches!(
        parse(&["neighbors", "--name", "parse", "--limit", "3"]),
        Ok(Command::Neighbors { limit: Some(3), .. })
    ));
    assert!(matches!(
        parse(&["neighbors", "--file", "lib.py", "--line", "2"]),
        Ok(Command::Neighbors { line: Some(2), .. })
    ));
    match parse(&[
        "impact",
        "--name",
        "parse",
        "--depth",
        "0",
        "--min-confidence",
        "0.5",
    ]) {
        Ok(Command::Impact {
            depth,
            min_confidence,
            ..
        }) => assert_eq!((depth, min_confidence), (Some(0), Some(0.5))),
        _ => panic!("impact did not parse"),
    }
    // A negative depth reaches the library check instead of clap's.
    assert!(matches!(
        parse(&["impact", "--name", "x", "--depth", "-1"]),
        Ok(Command::Impact {
            depth: Some(-1),
            ..
        })
    ));
}

#[test]
fn clap_rejects_a_bad_target() {
    for args in [
        &["neighbors"][..],
        &["neighbors", "--name", "a", "--file", "a.py", "--line", "1"],
        &["neighbors", "--name", "a", "--line", "1"],
        &["neighbors", "--file", "a.py"],
        &["impact", "--line", "1"],
        &["impact", "--name", "a", "--file", "a.py"],
    ] {
        assert!(parse(args).is_err(), "{args:?}");
    }
}

#[test]
fn the_cli_answers_equal_the_mcp_tool_text() {
    let repo = sample_repo();
    let home = tempdir().unwrap();
    let source = repo.path().to_string_lossy().into_owned();
    let content = [ContentType::Code];
    let mut cache = IndexCache::with_seam(DiskLoadOrBuild::with_base_dir(home.path()));
    let index = built(repo.path());

    let def = Query::Def {
        name: "parse".into(),
    };
    assert_eq!(
        answer(&index, &def).unwrap(),
        def_tool(&mut cache, Some(&source), None, "parse", None, &content)
    );

    let neighbors = Query::Neighbors {
        name: None,
        file: Some("lib.py".into()),
        line: Some(2),
        limit: Some(5),
    };
    let tool = neighbors_tool(
        &mut cache,
        Some(&source),
        None,
        None,
        Some("lib.py"),
        Some(2),
        Some(5),
        None,
        &content,
    );
    assert_eq!(answer(&index, &neighbors).unwrap(), tool);
    assert!(tool.contains("\"main\""), "{tool}");

    let options = ImpactOptions {
        depth: Some(4),
        ..Default::default()
    };
    let impact = Query::Impact {
        name: Some("parse".into()),
        file: None,
        line: None,
        options: options.clone(),
    };
    let tool = impact_tool(
        &mut cache,
        Some(&source),
        None,
        Some("parse"),
        None,
        None,
        &options,
        None,
        &content,
    );
    assert_eq!(answer(&index, &impact).unwrap(), tool);
    assert!(
        tool.contains("\"test_main\"") && tool.contains("\"distance\": 2"),
        "{tool}"
    );
}

#[test]
fn an_out_of_range_depth_is_an_error_with_the_range() {
    let repo = sample_repo();
    let index = built(repo.path());
    for depth in [0, 11, -1] {
        let query = Query::Impact {
            name: Some("parse".into()),
            file: None,
            line: None,
            options: ImpactOptions {
                depth: Some(depth),
                ..Default::default()
            },
        };
        let err = answer(&index, &query).unwrap_err();
        assert!(err.starts_with("depth must be between 1 and 10"), "{err}");
    }
}

#[test]
fn the_exit_code_follows_the_answer() {
    let repo = sample_repo();
    let saved = tempdir().unwrap();
    built(repo.path()).save(saved.path(), None).unwrap();
    let index = Some(saved.path().to_string_lossy().into_owned());
    let impact = |depth| {
        dispatch(Command::Impact {
            name: Some("parse".into()),
            file: None,
            line: None,
            paths: vec![],
            depth,
            min_confidence: None,
            limit: None,
            content: vec![],
            index: index.clone(),
            git_ref: None,
        })
    };
    assert_eq!(impact(None), EXIT_SUCCESS);
    assert_eq!(impact(Some(0)), EXIT_FAILURE);
    let def = dispatch(Command::Def {
        name: "parse".into(),
        paths: vec![],
        content: vec![],
        index: index.clone(),
        git_ref: None,
    });
    assert_eq!(def, EXIT_SUCCESS);
    let missing = dispatch(Command::Def {
        name: "parse".into(),
        paths: vec![],
        content: vec![],
        index: Some("/nonexistent/csp-index".into()),
        git_ref: None,
    });
    assert_eq!(missing, EXIT_FAILURE);
}
