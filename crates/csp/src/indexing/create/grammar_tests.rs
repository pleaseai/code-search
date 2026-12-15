//! Re-chunking line-chunked files once their grammar loads (#94). `.txt` has
//! no language, so chunking never touches the network; the missing grammar is
//! planted in the previous manifest and the availability check is injected.

use super::*;
use crate::indexing::dense::make_stub_model;
use tempfile::tempdir;

static BM25: Retriever = Retriever::Bm25;
const STALE: &str = "/*stale*/";

fn txt_options<'a>(model: &'a Model, root: &Path) -> CreateIndexOptions<'a> {
    CreateIndexOptions {
        retriever: Some(&BM25),
        extensions: Some(vec![".txt".to_string()]),
        content: Some(vec![ContentType::Docs]),
        display_root: Some(root.to_path_buf()),
        ..CreateIndexOptions::new(model)
    }
}

/// Index `a.txt` + `b.txt`, then mark `a.txt` as line-chunked for a missing
/// `fakelang` grammar and plant a sentinel in every cached chunk, so a chunk
/// that still carries it was reused rather than re-chunked.
fn previous_with_fallback(root: &Path, model: &Model) -> PreviousIndex {
    std::fs::write(root.join("a.txt"), "alpha line one\nalpha line two\n").unwrap();
    std::fs::write(root.join("b.txt"), "beta line one\nbeta line two\n").unwrap();
    let built =
        create_index_with_grammars(root, &txt_options(model, root), None, &|_| false).unwrap();
    let mut files = built.files;
    files.get_mut("a.txt").unwrap().missing_grammar = Some("fakelang".to_string());
    let chunks = built
        .chunks
        .into_iter()
        .map(|chunk| Chunk {
            content: format!("{}{STALE}", chunk.content),
            ..chunk
        })
        .collect();
    PreviousIndex::try_new(
        chunks,
        built.semantic_index.vectors,
        files,
        built.sparse_index,
        built.graph,
    )
    .unwrap()
}

fn content_of<'a>(result: &'a CreateIndexResult, path: &str) -> &'a str {
    &result
        .chunks
        .iter()
        .find(|chunk| chunk.file_path == path)
        .unwrap()
        .content
}

#[test]
fn a_line_chunked_file_is_rechunked_once_its_grammar_loads() {
    let dir = tempdir().unwrap();
    let model = make_stub_model(4);
    let previous = previous_with_fallback(dir.path(), &model);

    let rebuilt = create_index_with_grammars(
        dir.path(),
        &txt_options(&model, dir.path()),
        Some(previous),
        &|language| language == "fakelang",
    )
    .unwrap();

    // a.txt's bytes are unchanged, but its grammar now loads: re-chunked.
    assert!(!content_of(&rebuilt, "a.txt").ends_with(STALE));
    assert_eq!(rebuilt.files["a.txt"].missing_grammar, None);
    // b.txt was not line-chunked for a missing grammar: still reused.
    assert!(content_of(&rebuilt, "b.txt").ends_with(STALE));
}

#[test]
fn a_line_chunked_file_is_reused_while_its_grammar_is_missing() {
    let dir = tempdir().unwrap();
    let model = make_stub_model(4);
    let previous = previous_with_fallback(dir.path(), &model);

    let rebuilt = create_index_with_grammars(
        dir.path(),
        &txt_options(&model, dir.path()),
        Some(previous),
        &|_| false,
    )
    .unwrap();

    assert!(content_of(&rebuilt, "a.txt").ends_with(STALE));
    // The marker carries over, so the next rebuild checks the grammar again.
    assert_eq!(
        rebuilt.files["a.txt"].missing_grammar.as_deref(),
        Some("fakelang")
    );
}
