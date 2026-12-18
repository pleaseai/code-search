//! What a cached chunk depends on beyond the file's bytes (#94, ADR-0005): the
//! chunker's own logic and the tree-sitter grammars this build can load.
//!
//! - [`chunker_fingerprint`] hashes [`CHUNKER_VERSION`], the language-pack
//!   version, and the grammars compiled into this binary (the musl release
//!   links a curated set, ADR-0007; other builds link none and download). A
//!   cache whose `chunkerFingerprint` differs is rebuilt in full.
//! - A file that was line-chunked only because its grammar could not be loaded
//!   records the language in its manifest entry (`missingGrammar`); so does a
//!   `.h` file holding C++ that kept its C graph for want of the `cpp` grammar.
//!   [`files_to_rechunk`] picks those whose grammar now loads, checked with
//!   [`grammar_available_offline`]: no network, one check per language.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use tree_sitter_language_pack::LanguageRegistry;

use crate::chunking::source::CHUNKER_VERSION;
use crate::indexing::cache::sha256_hex;
use crate::indexing::files::EXTENSION_TO_LANGUAGE;
use crate::indexing::types::FileManifest;

/// The `tree-sitter-language-pack` version csp is built against. Cargo.toml
/// pins the crate with `=` so this stays exact; a test checks it against
/// `Cargo.lock`. A pack upgrade can change any grammar, so it is part of
/// [`chunker_fingerprint`].
pub const LANGUAGE_PACK_VERSION: &str = "1.9.1";

static FINGERPRINT: LazyLock<String> = LazyLock::new(|| {
    let mut compiled_in: Vec<&str> = EXTENSION_TO_LANGUAGE
        .iter()
        .map(|&(_, language)| language)
        .filter(|language| tree_sitter_language_pack::has_parser(language))
        .collect();
    compiled_in.sort_unstable();
    compiled_in.dedup();
    let input = format!(
        "chunker={CHUNKER_VERSION};pack={LANGUAGE_PACK_VERSION};compiled-in={}",
        compiled_in.join(",")
    );
    sha256_hex(input.as_bytes())
});

/// Hash of everything besides a file's bytes and the chunk length that decides
/// its chunks: [`CHUNKER_VERSION`], [`LANGUAGE_PACK_VERSION`], and the csp
/// languages whose grammar is compiled into this binary. Grammars downloaded
/// at runtime are not part of it; `missingGrammar` covers those per file.
pub fn chunker_fingerprint() -> &'static str {
    &FINGERPRINT
}

/// A registry that never downloads: compiled-in grammars plus the language
/// pack's on-disk download cache. Successful loads stay cached in it; failed
/// ones are retried on the next lookup.
static OFFLINE_REGISTRY: LazyLock<LanguageRegistry> = LazyLock::new(|| {
    let registry = LanguageRegistry::new();
    if let Ok(dir) = tree_sitter_language_pack::cache_dir() {
        registry.add_extra_libs_dir(PathBuf::from(dir));
    }
    registry
});

/// Whether `language`'s grammar loads right now without network access:
/// compiled in, or already downloaded and loadable. A grammar file that is
/// present but cannot be loaded (a static musl binary cannot `dlopen`) is not
/// available, so such files are not re-chunked over and over.
pub fn grammar_available_offline(language: &str) -> bool {
    OFFLINE_REGISTRY.get_language(language).is_ok()
}

/// Indexed paths of files that recorded a missing grammar (`missingGrammar`) which
/// `available` now reports as loadable. `available` runs once per language.
pub(crate) fn files_to_rechunk(
    files: &FileManifest,
    available: &dyn Fn(&str) -> bool,
) -> HashSet<String> {
    let mut checked: HashMap<&str, bool> = HashMap::new();
    files
        .iter()
        .filter(|(_, entry)| {
            entry.missing_grammar.as_deref().is_some_and(|language| {
                *checked
                    .entry(language)
                    .or_insert_with(|| available(language))
            })
        })
        .map(|(path, _)| path.clone())
        .collect()
}

#[cfg(test)]
mod tests;
