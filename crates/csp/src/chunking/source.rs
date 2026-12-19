//! Public chunking entry point. Port of semble `chunking/chunking.py`.
//!
//! Takes raw source text and a language hint and returns concrete [`Chunk`]
//! values with 1-indexed line numbers, using the AST chunker when the language
//! is supported and the line fallback otherwise. Only `\n` counts as a newline
//! for line numbering (semble parity).

use super::core::{
    chunk_lines, is_supported_language, try_chunk_with_definitions, try_graph, AstFailure,
    ChunkBoundary,
};
use super::cpp_header::wants_cpp_graph;
use crate::graph::FileGraph;
use crate::ranking::penalties::is_test_path;
use crate::types::{Chunk, Definition};

/// The desired length of chunks in characters (semble `_DESIRED_CHUNK_LENGTH_CHARS`).
pub const DESIRED_CHUNK_LENGTH_CHARS: usize = 750;

/// Version of csp's own chunking logic, recorded (hashed with the grammar set)
/// in each cached index's `chunkerFingerprint`. **Bump it whenever unchanged
/// input can chunk differently**: the AST merge in `core.rs`, the line
/// fallback, the line numbering below, the extension → language map in
/// `indexing/files.rs`, or which definitions are extracted (the tags queries,
/// `DEFINITION_KINDS`, the attribution to chunks), or which call-graph facts
/// are extracted (the graph queries in `chunking/graph.rs`, and which files
/// count as tests: `is_test_path`, stored as `FileGraph::test`). A bump makes
/// every cached index rebuild in full (ADR-0005). `DESIRED_CHUNK_LENGTH_CHARS`
/// is recorded separately. v2: call-graph facts (#132). v3: Rust in-module test
/// files count as tests (#278).
pub const CHUNKER_VERSION: u32 = 3;

/// The chunks of one file, plus why it was line-chunked when it had a grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceChunks {
    pub chunks: Vec<Chunk>,
    /// The language whose pack grammar could not be loaded, so the file fell
    /// back to line chunking. `None` when the file was AST-chunked, has no
    /// pack language, or its grammar loaded but the parse failed. Also `cpp`
    /// for a `.h` file that holds C++ when the C++ grammar could not be
    /// loaded: it keeps its C chunks and C graph until that grammar loads.
    pub missing_grammar: Option<String>,
    /// The file's call-graph facts (#132): `None` when its definitions were
    /// not extracted (line-chunked, or no usable tags query).
    pub graph: Option<FileGraph>,
}

/// Chunk pre-read source text.
pub fn chunk_source(source: &str, file_path: &str, language: Option<&str>) -> Vec<Chunk> {
    chunk_source_detailed(source, file_path, language).chunks
}

/// [`chunk_source`], also reporting a grammar that could not be loaded.
///
/// A `.h` file detected as C whose C parse has errors and whose code carries a
/// C++ marker takes its graph facts from a C++ parse (#297); its chunks and
/// definitions keep the C parse.
pub fn chunk_source_detailed(
    source: &str,
    file_path: &str,
    language: Option<&str>,
) -> SourceChunks {
    chunk_source_with(source, file_path, language, &|text| {
        try_graph(text, "cpp", DESIRED_CHUNK_LENGTH_CHARS)
    })
}

/// [`chunk_source_detailed`] with the C++ graph pass injected, so a test can
/// stand in for a C++ grammar that cannot load.
fn chunk_source_with(
    source: &str,
    file_path: &str,
    language: Option<&str>,
    cpp_graph: &dyn Fn(&str) -> Result<Option<FileGraph>, AstFailure>,
) -> SourceChunks {
    if source.trim().is_empty() {
        return SourceChunks {
            chunks: Vec::new(),
            missing_grammar: None,
            graph: None,
        };
    }

    let mut boundaries: Option<Vec<ChunkBoundary>> = None;
    let mut definitions = None;
    let mut graph = None;
    let mut missing_grammar = None;
    if let Some(lang) = language {
        if is_supported_language(lang) {
            match try_chunk_with_definitions(source, lang, DESIRED_CHUNK_LENGTH_CHARS) {
                Ok(found) => {
                    boundaries = Some(found.boundaries);
                    definitions = found.definitions;
                    graph = found.graph;
                    if graph.is_some() && wants_cpp_graph(file_path, lang, found.has_error, source)
                    {
                        match cpp_graph(source) {
                            Ok(Some(cpp)) => graph = Some(FileGraph { cpp: true, ..cpp }),
                            // Keep the C graph, and redo the file once the
                            // C++ grammar loads (`files_to_rechunk`).
                            Err(AstFailure::NoGrammar) => missing_grammar = Some("cpp".to_string()),
                            Ok(None) | Err(AstFailure::Parse) => {}
                        }
                    }
                    graph = graph.map(|graph| FileGraph {
                        test: is_test_path(file_path),
                        ..graph
                    });
                }
                Err(AstFailure::NoGrammar) => missing_grammar = Some(lang.to_string()),
                Err(AstFailure::Parse) => {}
            }
        }
    }
    // A failed AST chunk leaves `None` — fall through to the line chunker,
    // whose chunks carry no extracted definitions.
    let boundaries = boundaries.unwrap_or_else(|| chunk_lines(source, DESIRED_CHUNK_LENGTH_CHARS));
    SourceChunks {
        chunks: to_chunks(source, file_path, language, boundaries, definitions),
        missing_grammar,
        graph,
    }
}

/// Turn character-offset boundaries into [`Chunk`]s with 1-indexed lines,
/// attaching each boundary's definitions when they were extracted.
fn to_chunks(
    source: &str,
    file_path: &str,
    language: Option<&str>,
    boundaries: Vec<ChunkBoundary>,
    definitions: Option<Vec<Vec<Definition>>>,
) -> Vec<Chunk> {
    let mut definitions = definitions.map(Vec::into_iter);
    // Resolve 1-indexed line numbers in a single forward pass over the source's
    // characters (boundaries are sorted by start offset).
    let chars: Vec<char> = source.chars().collect();
    let mut chunks = Vec::new();
    let mut cursor = 0usize;
    let mut line = 1u32;

    for boundary in boundaries {
        // Clamp to start so zero-length chunks don't produce an off-by-one.
        let end_index = boundary.end.saturating_sub(1).max(boundary.start);
        let upper = (end_index + 1).min(chars.len());
        let content: String = chars[boundary.start.min(chars.len())..upper]
            .iter()
            .collect();
        line = advance_to(&chars, &mut cursor, boundary.start, line);
        let start_line = line;
        line = advance_to(&chars, &mut cursor, end_index, line);
        let end_line = line;
        chunks.push(Chunk {
            content,
            file_path: file_path.to_string(),
            start_line,
            end_line,
            language: language.map(str::to_string),
            definitions: definitions.as_mut().map(|d| d.next().unwrap_or_default()),
        });
    }

    chunks
}

/// Advance `cursor` to `target` (clamped to the source length), counting `\n`
/// newlines, and return the resulting 1-indexed line.
fn advance_to(chars: &[char], cursor: &mut usize, target: usize, mut line: u32) -> u32 {
    let limit = target.min(chars.len());
    while *cursor < limit {
        if chars[*cursor] == '\n' {
            line += 1;
        }
        *cursor += 1;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_source() {
        assert_eq!(chunk_source("", "foo.txt", None), vec![]);
    }

    #[test]
    fn whitespace_only_source() {
        assert_eq!(chunk_source("   \n\t\n  ", "foo.txt", None), vec![]);
    }

    #[test]
    fn short_plain_text_single_chunk() {
        let chunks = chunk_source("hello\nworld\n", "foo.txt", None);
        assert_eq!(chunks.len(), 1);
        let c = &chunks[0];
        assert_eq!(c.file_path, "foo.txt");
        assert_eq!(c.language, None);
        assert_eq!(c.start_line, 1);
        assert_eq!(c.end_line, 2);
        assert!(c.content.starts_with("hello\nworld"));
    }

    #[test]
    fn long_source_chunks_within_desired_length() {
        let line = format!("{}\n", "x".repeat(49)); // 50 chars/line
        let src = line.repeat(60); // 3000 chars
        assert_eq!(src.chars().count(), 3000);
        let chunks = chunk_source(&src, "big.txt", None);
        assert!(chunks.len() >= 2);
        for c in &chunks {
            assert!(c.content.chars().count() <= DESIRED_CHUNK_LENGTH_CHARS);
        }
    }

    #[test]
    fn one_indexed_line_numbers() {
        let chunks = chunk_source("line1\nline2\nline3\nline4\n", "foo.txt", None);
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].start_line, 1);
        assert_eq!(chunks[0].end_line, 4);
    }

    #[test]
    fn falls_back_for_unsupported_language() {
        let chunks = chunk_source("a\nb\nc\n", "foo.xyz", Some("not-a-real-language"));
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].start_line, 1);
        assert_eq!(chunks[0].language.as_deref(), Some("not-a-real-language"));
    }

    #[test]
    fn preserves_file_path_on_every_chunk() {
        let src = format!("{}\n", "a".repeat(100)).repeat(50);
        let chunks = chunk_source(&src, "path/to/file.txt", None);
        assert!(!chunks.is_empty());
        for c in &chunks {
            assert_eq!(c.file_path, "path/to/file.txt");
        }
    }

    #[test]
    fn multi_chunk_line_ranges_are_contiguous() {
        let lines: Vec<String> = (0..100)
            .map(|i| format!("{i:03} {}", "x".repeat(35)))
            .collect();
        let src = format!("{}\n", lines.join("\n"));
        let chunks = chunk_source(&src, "foo.txt", None);
        assert!(chunks.len() >= 2);
        assert_eq!(chunks[0].start_line, 1);
        for w in chunks.windows(2) {
            assert!(w[1].start_line >= w[0].end_line);
        }
    }

    #[test]
    fn bare_cr_line_endings_do_not_advance_line_numbers() {
        // Known limitation (#263, upstream parity): only `\n` advances the line
        // number, so a bare-`\r` file reports line 1 for every chunk.
        let lines: Vec<String> = (0..100)
            .map(|i| format!("{i:03} {}", "x".repeat(35)))
            .collect();
        let bare_cr = chunk_source(&format!("{}\r", lines.join("\r")), "foo.txt", None);
        assert!(bare_cr.len() >= 2);
        for c in &bare_cr {
            assert_eq!((c.start_line, c.end_line), (1, 1));
        }
        // `\r\n` counts its `\n` once, so line numbers advance normally.
        let crlf = chunk_source(&format!("{}\r\n", lines.join("\r\n")), "foo.txt", None);
        assert!(crlf.len() >= 2);
        assert_eq!(crlf[0].start_line, 1);
        assert_eq!(crlf[1].start_line, crlf[0].end_line + 1);
        assert_eq!(crlf.last().unwrap().end_line, 100);
    }

    #[test]
    fn line_fallback_chunks_carry_no_definitions() {
        let chunks = chunk_source("a\nb\nc\n", "foo.xyz", Some("not-a-real-language"));
        assert_eq!(chunks[0].definitions, None);
        let chunks = chunk_source("hello\n", "foo.txt", None);
        assert_eq!(chunks[0].definitions, None);
    }

    #[test]
    fn line_fallback_files_carry_no_graph() {
        let detailed = chunk_source_detailed("a\nb\n", "foo.xyz", Some("not-a-real-language"));
        assert_eq!(detailed.graph, None);
        assert_eq!(
            chunk_source_detailed("hello\n", "foo.txt", None).graph,
            None
        );
    }

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn graph_facts_carry_the_test_flag_of_their_path() {
        let src = "def test_f():\n    f()\n";
        let test = chunk_source_detailed(src, "tests/test_a.py", Some("python"));
        let plain = chunk_source_detailed(src, "src/a.py", Some("python"));
        assert!(test.graph.expect("extracted").test);
        let plain = plain.graph.expect("extracted");
        assert!(!plain.test);
        assert_eq!(plain.calls.len(), 1);
    }

    #[test]
    fn extracted_definitions_attach_to_their_chunks_in_order() {
        let source = "def a():\n    pass\ndef b():\n    pass\n";
        let cut = source.find("def b").unwrap();
        let boundaries = vec![
            ChunkBoundary { start: 0, end: cut },
            ChunkBoundary {
                start: cut,
                end: source.len(),
            },
        ];
        let def = |name: &str, line| Definition {
            name: name.to_string(),
            kind: "function".to_string(),
            line,
        };
        let chunks = to_chunks(
            source,
            "a.py",
            Some("python"),
            boundaries,
            Some(vec![vec![def("a", 1)], vec![]]),
        );
        assert_eq!(chunks[0].definitions, Some(vec![def("a", 1)]));
        assert_eq!(chunks[1].definitions, Some(vec![]));
        assert_eq!((chunks[1].start_line, chunks[1].end_line), (3, 4));
    }

    /// A C++ graph pass that must never run.
    fn no_cpp_pass(text: &str) -> Result<Option<FileGraph>, AstFailure> {
        panic!("C++ graph pass ran on {text:?}")
    }

    const CPP_HEADER: &str =
        "class Repo {\n public:\n  void save() {}\n};\nclass Store {\n  Repo repo;\n public:\n  void flush() { repo.save(); }\n};\n";

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn plain_c_headers_never_get_the_cpp_pass() {
        // AC-008: (source, whether its C parse has errors).
        let cases = [
            ("struct point { int x, y; };\nint add(int a, int b) { return sum(a, b); }\n", false),
            // C++ named only in a comment or a string, on a clean C parse.
            ("// class A { public: }; namespace n\nint f(void) { return g(); }\n", false),
            ("const char *s = \"std::string\";\nint f(void) { return g(); }\n", false),
            // C++ keywords used as identifiers, with a parse error elsewhere.
            ("int new = 1;\nint class = 2;\nint f(void) { return g(new, class); }\nint broken(;\n", true),
            // C++ named only in a comment or a string, with a parse error.
            ("/* namespace n { template <class T> } */\nint f(void) { g(); }\nint broken(;\n", true),
            ("const char *p = \"public: ::\";\nint f(void) { g(); }\nint broken(;\n", true),
        ];
        for (src, errors) in cases {
            let ast = try_chunk_with_definitions(src, "c", DESIRED_CHUNK_LENGTH_CHARS).unwrap();
            assert_eq!(ast.has_error, errors, "{src}");
            let got = chunk_source_with(src, "x.h", Some("c"), &no_cpp_pass);
            assert_eq!(got, chunk_source_detailed(src, "x.h", Some("c")), "{src}");
            assert_eq!(got.missing_grammar, None, "{src}");
            assert!(got.graph.is_some_and(|g| !g.calls.is_empty()), "{src}");
        }
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_pass_replaces_only_the_graph_of_a_header() {
        let ast = try_chunk_with_definitions(CPP_HEADER, "c", DESIRED_CHUNK_LENGTH_CHARS).unwrap();
        assert!(ast.has_error);
        let with = chunk_source_detailed(CPP_HEADER, "store.h", Some("c"));
        let without = chunk_source_with(CPP_HEADER, "store.h", Some("c"), &|_| Ok(None));
        assert_eq!(with.chunks, without.chunks);
        assert!(with.chunks.iter().all(|c| c.definitions.is_some()));
        assert_eq!(with.missing_grammar, None);
        assert_ne!(with.graph, without.graph);
        let cpp = try_graph(CPP_HEADER, "cpp", DESIRED_CHUNK_LENGTH_CHARS).unwrap();
        // The header's facts are the C++ parse's, marked as such.
        assert_eq!(with.graph, cpp.map(|g| FileGraph { cpp: true, ..g }));
        assert!(without.graph.as_ref().is_some_and(|g| !g.cpp));
        // The same text in a `.c` file keeps its C graph.
        let c_file = chunk_source_with(CPP_HEADER, "store.c", Some("c"), &no_cpp_pass);
        assert_eq!(c_file.graph, without.graph);
    }

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn header_keeps_its_c_graph_when_the_cpp_grammar_is_missing() {
        let no_grammar = |_: &str| Err(AstFailure::NoGrammar);
        let missing = chunk_source_with(CPP_HEADER, "store.h", Some("c"), &no_grammar);
        let c_only = chunk_source_with(CPP_HEADER, "store.h", Some("c"), &|_| Ok(None));
        assert_eq!(missing.missing_grammar.as_deref(), Some("cpp"));
        assert_eq!(missing.chunks, c_only.chunks);
        assert_eq!(missing.graph, c_only.graph);
        assert!(missing.graph.is_some_and(|g| !g.symbols.is_empty()));
    }

    #[test]
    #[ignore = "downloads a tree-sitter grammar from GitHub releases"]
    fn ast_chunks_carry_their_definitions() {
        let chunks = chunk_source("class Foo:\n    pass\n", "foo.py", Some("python"));
        let defs = chunks[0].definitions.as_ref().expect("extracted");
        assert_eq!(
            defs,
            &vec![Definition {
                name: "Foo".into(),
                kind: "class".into(),
                line: 1
            }]
        );
    }
}
