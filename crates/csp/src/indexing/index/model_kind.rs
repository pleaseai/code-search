//! Dense-model compatibility of a persisted index (#166).
//!
//! The deterministic stub embedder (the offline fallback) and the default
//! Model2Vec model share a dimension, so the dimension check in
//! [`CspIndex::load_from_disk`](super::CspIndex::load_from_disk) cannot tell
//! their vectors apart. The manifest's `modelKind` can.

use std::path::Path;

/// `Err` when the persisted vectors were embedded by a different kind of model
/// (`built_with`, the manifest's `modelKind`) than the one that will embed
/// queries (`query`, [`Model::kind`](crate::indexing::dense::Model::kind)):
/// scores across the two embedding spaces are meaningless.
///
/// `modelKind` is optional in the manifest, and an index without it can't be
/// checked, so `None` passes.
pub(super) fn check_model_kind(
    dir: &Path,
    model_id: &str,
    built_with: Option<&str>,
    query: &str,
) -> Result<(), String> {
    let Some(built_with) = built_with.filter(|built| *built != query) else {
        return Ok(());
    };
    let fix = if query == "stub" {
        format!(
            "The model '{model_id}' could not be loaded, so csp fell back to the stub embedder. \
             Restore network or Hugging Face cache access, or rebuild it with `csp index`."
        )
    } else {
        "Rebuild it with `csp index`.".to_string()
    };
    Err(format!(
        "Persisted index at {} was built with the {built_with} embedder but the query model is \
         {query}. {fix}",
        dir.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIR: &str = "/tmp/idx";

    #[test]
    fn stub_built_index_with_real_query_model_fails() {
        let err = check_model_kind(Path::new(DIR), "m", Some("stub"), "static").unwrap_err();
        assert!(err.contains("built with the stub embedder"), "{err}");
        assert!(err.contains("query model is static"), "{err}");
        assert!(err.contains("Rebuild it with `csp index`"), "{err}");
    }

    #[test]
    fn real_built_index_with_stub_query_model_fails_and_names_the_load_failure() {
        let err = check_model_kind(Path::new(DIR), "m", Some("static"), "stub").unwrap_err();
        assert!(err.contains("built with the static embedder"), "{err}");
        assert!(err.contains("query model is stub"), "{err}");
        assert!(err.contains("'m' could not be loaded"), "{err}");
        assert!(err.contains("`csp index`"), "{err}");
    }

    #[test]
    fn matching_or_unrecorded_kind_passes() {
        let dir = Path::new(DIR);
        assert!(check_model_kind(dir, "m", Some("static"), "static").is_ok());
        assert!(check_model_kind(dir, "m", Some("stub"), "stub").is_ok());
        assert!(check_model_kind(dir, "m", None, "static").is_ok());
    }
}
