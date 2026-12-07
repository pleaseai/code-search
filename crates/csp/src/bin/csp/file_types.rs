//! `csp file-types`: list the file extensions indexed per content type.
//! Port of upstream semble #299 (`cli.py` `file-types`).

use std::collections::BTreeMap;

use csp::indexing::files::get_extensions;
use csp::types::ContentType;

/// Map each requested content type to the extensions the indexer collects for
/// it. `ContentType`'s `Ord` keeps the keys in canonical `code`, `docs`,
/// `config` order regardless of the order the flags were given in.
fn file_types(types: &[ContentType]) -> BTreeMap<ContentType, Vec<String>> {
    types
        .iter()
        .map(|&ct| (ct, get_extensions(&[ct], None)))
        .collect()
}

/// JSON output for `file-types`: `{"code": [".rs", ...], "docs": [...], ...}`.
pub(crate) fn file_types_output(types: &[ContentType]) -> String {
    serde_json::to_string(&file_types(types)).expect("string-keyed map serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{resolve_content, Cli, Command};
    use clap::Parser;

    /// Parse `csp file-types <args>` and return its raw JSON output.
    fn run(args: &[&str]) -> String {
        let argv = ["csp", "file-types"].iter().chain(args.iter());
        let Command::FileTypes { content } = Cli::try_parse_from(argv).unwrap().command else {
            panic!("expected the file-types subcommand");
        };
        file_types_output(&resolve_content(&content))
    }

    /// Top-level keys in the order they appear in the raw output (a parsed
    /// `Value` may re-sort them, depending on serde_json's `preserve_order`).
    fn keys(out: &str) -> Vec<String> {
        let value: serde_json::Value = serde_json::from_str(out).unwrap();
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort_by_key(|k| out.find(&format!("\"{k}\":")).unwrap());
        keys
    }

    #[test]
    fn file_types_json_shape_per_content_flag() {
        assert_eq!(keys(&run(&[])), ["code", "docs", "config"]);
        assert_eq!(
            keys(&run(&["--content", "all"])),
            ["code", "docs", "config"]
        );
        assert_eq!(keys(&run(&["--content", "docs"])), ["docs"]);
        assert_eq!(
            keys(&run(&["--content", "config", "code"])),
            ["code", "config"]
        );
    }

    #[test]
    fn file_types_lists_come_from_get_extensions() {
        let out: serde_json::Value = serde_json::from_str(&run(&[])).unwrap();
        for ct in [ContentType::Code, ContentType::Docs, ContentType::Config] {
            let listed: Vec<String> = serde_json::from_value(out[ct.as_str()].clone()).unwrap();
            assert!(!listed.is_empty(), "{} lists no extensions", ct.as_str());
            assert_eq!(listed, get_extensions(&[ct], None));
        }
    }

    #[test]
    fn file_types_rejects_unknown_content() {
        assert!(Cli::try_parse_from(["csp", "file-types", "--content", "bogus"]).is_err());
    }
}
