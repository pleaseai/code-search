//! Grammar revalidation for the MCP session cache (#94).
//!
//! A file line-chunked because its grammar could not be loaded records that
//! language (`missingGrammar`). The source fingerprint can't see the grammar
//! arrive later, so a cached entry is also checked for a missing grammar that
//! now loads; the rebuild then re-chunks just those files.

use crate::indexing::grammars::files_to_rechunk;
use crate::indexing::index::CspIndex;

use super::LoadOrBuild;

/// Whether a file of `index` was line-chunked for a grammar `seam` now loads.
pub(super) fn missing_grammar_loads<S: LoadOrBuild>(seam: &S, index: &CspIndex) -> bool {
    !files_to_rechunk(&index.files, &|language| seam.grammar_available(language)).is_empty()
}

#[cfg(test)]
mod tests;
