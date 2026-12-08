//! Dense-model compatibility of a persisted index (#166).
//!
//! The deterministic stub embedder (the offline fallback) and the default
//! Model2Vec model share a dimension, so the dimension check in
//! [`CspIndex::load_from_disk`](super::CspIndex::load_from_disk) cannot tell
//! their vectors apart. The manifest's `modelKind` can.

use std::path::Path;

/// The model that embeds queries for a persisted index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueryModel {
    /// The model that loaded.
    Loaded,
    /// A stub of the index's dimension, standing in for a loaded model of
    /// another dimension. Consistent only with stub vectors, or with vectors
    /// whose kind is unrecorded.
    StubOfIndexDim,
}

/// Decide how queries are embedded for a persisted index whose vectors were
/// embedded by a `built_with` model (the manifest's `modelKind`) when the
/// manifest's model loaded as a `query_kind` model
/// ([`Model::kind`](crate::indexing::dense::Model::kind)) of `query_dim`
/// dimensions against `index_dim`-dimensional vectors.
///
/// `Err` when the two embedding spaces differ, so scores between them would be
/// meaningless; otherwise which model embeds queries ([`QueryModel`]).
///
/// The kind is checked on the model that actually loaded, before any stub
/// stands in for it: a stub-built index must fail once the real model loads,
/// whatever that model's dimension. `modelKind` is optional in the manifest,
/// and an index without it can't be checked, so `None` keeps the old
/// dimension-only alignment.
pub(super) fn check_query_model(
    dir: &Path,
    model_id: &str,
    built_with: Option<&str>,
    query_kind: &str,
    query_dim: usize,
    index_dim: usize,
) -> Result<QueryModel, String> {
    check_model_kind(dir, model_id, built_with, query_kind)?;
    if query_dim == index_dim {
        return Ok(QueryModel::Loaded);
    }
    if built_with == Some("static") {
        return Err(format!(
            "Persisted index at {} holds {index_dim}-dimensional vectors but the model \
             '{model_id}' now embeds {query_dim} dimensions. Rebuild it with `csp index`.",
            dir.display()
        ));
    }
    Ok(QueryModel::StubOfIndexDim)
}

/// `Err` when `built_with` is recorded and differs from `query`.
fn check_model_kind(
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

    /// A stub-built index fails once the real model loads even when that
    /// model's dimension differs, rather than being served through a stub
    /// stand-in of the index's dimension.
    #[test]
    fn stub_built_index_fails_when_the_recovered_model_has_another_dimension() {
        let err =
            check_query_model(Path::new(DIR), "m", Some("stub"), "static", 384, 256).unwrap_err();
        assert!(err.contains("built with the stub embedder"), "{err}");
        assert!(err.contains("query model is static"), "{err}");
    }

    /// Real vectors are not queried through a stub when the model's dimension
    /// changed under the same id.
    #[test]
    fn static_index_fails_when_the_model_dimension_changed() {
        let err =
            check_query_model(Path::new(DIR), "m", Some("static"), "static", 384, 256).unwrap_err();
        assert!(err.contains("256-dimensional vectors"), "{err}");
        assert!(err.contains("now embeds 384 dimensions"), "{err}");
        assert!(err.contains("`csp index`"), "{err}");
    }

    /// A stub stands in only where it matches the vectors: stub vectors, or an
    /// index that doesn't record its kind.
    #[test]
    fn dimension_mismatch_uses_a_stub_only_for_stub_or_unrecorded_vectors() {
        let dir = Path::new(DIR);
        assert_eq!(
            check_query_model(dir, "m", Some("stub"), "stub", 256, 4),
            Ok(QueryModel::StubOfIndexDim)
        );
        assert_eq!(
            check_query_model(dir, "m", None, "static", 384, 256),
            Ok(QueryModel::StubOfIndexDim)
        );
        assert_eq!(
            check_query_model(dir, "m", Some("static"), "static", 256, 256),
            Ok(QueryModel::Loaded)
        );
    }

    #[test]
    fn matching_or_unrecorded_kind_passes() {
        let dir = Path::new(DIR);
        assert!(check_model_kind(dir, "m", Some("static"), "static").is_ok());
        assert!(check_model_kind(dir, "m", Some("stub"), "stub").is_ok());
        assert!(check_model_kind(dir, "m", None, "static").is_ok());
    }
}
