//! The Shimmer retriever through `create_index_from_path`, on a synthetic
//! identity model so no download is needed.

use super::*;
use crate::indexing::sparse_index::tests::identity_model;

fn shimmer() -> Retriever {
    Retriever::Shimmer {
        model: identity_model(),
        model_id: "csp-test/identity".into(),
    }
}

/// An incremental rebuild through Shimmer's strict `set_doc_order`: changed,
/// added, and deleted files leave a document order that lists every chunk once.
#[test]
fn shimmer_incremental_rebuild_keeps_a_strict_doc_order() {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    write_files(
        &root,
        &[
            ("keep.ts", "export const keep = 1\n"),
            ("change.ts", "export const change = 1\n"),
            ("gone.ts", "export const gone = 1\n"),
        ],
    );
    let model = make_stub_model(4);
    let shimmer = shimmer();
    let options = CreateIndexOptions {
        retriever: Some(&shimmer),
        ..opts(&model, Some(root.clone()))
    };
    let before = create_index_from_path(&root, &options, None).unwrap();
    assert_eq!(before.sparse_index.kind(), "shimmer");

    write_files(
        &root,
        &[
            (
                "change.ts",
                "export const change = 2\nexport const more = 3\n",
            ),
            ("added.ts", "export const added = 1\n"),
        ],
    );
    std::fs::remove_file(root.join("gone.ts")).unwrap();
    let after = create_index_from_path(&root, &options, Some(into_previous(before))).unwrap();
    let expected: Vec<String> = after
        .files
        .iter()
        .flat_map(|(path, entry)| {
            (0..entry.count).map(move |slot| (entry.start + slot, make_chunk_id(path, slot)))
        })
        .collect::<std::collections::BTreeMap<_, _>>()
        .into_values()
        .collect();
    assert_eq!(after.sparse_index.doc_order(), expected.as_slice());
}

/// A previous index built by another retriever is not reused.
#[test]
fn previous_index_of_another_retriever_is_discarded() {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    write_files(&root, &[("a.ts", "export const a = 1\n")]);
    let model = make_stub_model(4);
    let before = create_index_from_path(&root, &opts(&model, Some(root.clone())), None).unwrap();
    let shimmer = shimmer();
    let options = CreateIndexOptions {
        retriever: Some(&shimmer),
        ..opts(&model, Some(root.clone()))
    };
    let after = create_index_from_path(&root, &options, Some(into_previous(before))).unwrap();
    assert_eq!(after.sparse_index.kind(), "shimmer");
    assert_eq!(after.sparse_index.num_docs(), after.chunks.len());
}

/// A previous Shimmer index built with another model is not reused either:
/// its unchanged files would keep the old model's weights.
#[test]
fn previous_index_of_another_shimmer_model_is_discarded() {
    let dir = tempdir().unwrap();
    let root = dir.path().to_path_buf();
    write_files(&root, &[("a.ts", "export const a = 1\n")]);
    let model = make_stub_model(4);
    let (first, second) = (shimmer(), shimmer());
    let build = |retriever, previous| {
        let options = CreateIndexOptions {
            retriever: Some(retriever),
            ..opts(&model, Some(root.clone()))
        };
        create_index_from_path(&root, &options, previous).unwrap()
    };
    let before = build(&first, None);
    assert!(first.matches(&before.sparse_index));
    assert!(!second.matches(&before.sparse_index));
    let after = build(&second, Some(into_previous(before)));
    assert!(second.matches(&after.sparse_index));
    assert_eq!(after.sparse_index.num_docs(), after.chunks.len());
}
