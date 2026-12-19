//! C++ in `.h` headers (#297).
//!
//! `.h` is detected as C, and the C grammar reads a C++ class as a function
//! definition with `ERROR` nodes, so its methods get no owner. A `.h` file
//! whose C parse has errors and whose code carries a C++ marker gets its graph
//! facts from a second, C++ parse; its chunks and definitions keep the C parse.

/// Whether a `.h` file detected as C should get a C++ graph pass: its C parse
/// has errors (`has_error`) and its code carries a C++ marker. A clean C parse
/// never does, so a plain C header keeps its C graph.
pub(super) fn wants_cpp_graph(
    file_path: &str,
    language: &str,
    has_error: bool,
    text: &str,
) -> bool {
    has_error && language == "c" && is_h_file(file_path) && has_cpp_marker(text)
}

/// Whether `file_path` has the `.h` extension, in any case (as language
/// detection reads it).
fn is_h_file(file_path: &str) -> bool {
    let bytes = file_path.as_bytes();
    bytes.len() >= 2 && bytes[bytes.len() - 2..].eq_ignore_ascii_case(b".h")
}

/// Whether `text`, outside comments and string and character literals,
/// carries a C++ marker: `namespace`, `template <`, `::`, or `class`/`struct`
/// followed later by an access specifier (`public:`, `private:`, `protected:`).
fn has_cpp_marker(text: &str) -> bool {
    let code = directives_to_boundaries(&strip_comments_and_literals(text));
    let tokens = tokenize(&code);
    // Brace depth, the depth of each open `class`/`struct` body, and whether
    // a class/struct head is awaiting its `{` (a `;` ends a forward use).
    let mut depth = 0usize;
    let mut bodies: Vec<usize> = Vec::new();
    let mut head = false;
    for (i, &token) in tokens.iter().enumerate() {
        let next = tokens.get(i + 1).copied();
        match token {
            "::" => return true,
            "namespace" if is_namespace_shape(&tokens, i) => return true,
            "template" if is_template_shape(&tokens, i) => return true,
            "class" | "struct" if is_definition_head(&tokens, i) => head = true,
            "{" => {
                depth += 1;
                if head {
                    bodies.push(depth);
                    head = false;
                }
            }
            "}" => {
                if bodies.last() == Some(&depth) {
                    bodies.pop();
                }
                depth = depth.saturating_sub(1);
            }
            ";" => head = false,
            "public" | "private" | "protected"
                if next == Some(":") && bodies.last() == Some(&depth) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Whether the `class`/`struct` token at `i` opens a definition: an optional
/// name, an optional `final`, then `{` or a `:` base clause. A type use such as
/// `struct S *s` is not one.
fn is_definition_head(tokens: &[&str], i: usize) -> bool {
    let ident = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_');
    let mut j = i + 1;
    if tokens.get(j).is_some_and(|t| ident(t)) {
        j += 1;
        if tokens.get(j) == Some(&"final") {
            j += 1;
        }
    }
    matches!(tokens.get(j), Some(&"{" | &":"))
}

/// `code` with each preprocessor directive line (a first non-blank `#`, with
/// its backslash-newline continuations) replaced by `;`, so a directive is a
/// statement boundary and never contributes tokens of its own.
fn directives_to_boundaries(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    let mut in_directive = false;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if !in_directive && !body.trim_start().starts_with('#') {
            out.push_str(line);
            continue;
        }
        if !in_directive {
            out.push(';');
        }
        in_directive = body.ends_with('\\');
        out.push('\n');
    }
    out
}

/// Whether the `template` token at `i` starts a template declaration:
/// at statement start, then `<>` or `<` with `typename`/`class`/a type and a
/// name. `template` is a valid C identifier (`if (template < limit)`).
fn is_template_shape(tokens: &[&str], i: usize) -> bool {
    let at_start = i == 0 || matches!(tokens[i - 1], ";" | "}" | "{" | ">" | "export");
    if !at_start || tokens.get(i + 1) != Some(&"<") {
        return false;
    }
    let ident = |t: &&str| t.chars().all(|c| c.is_alphanumeric() || c == '_');
    match (tokens.get(i + 2), tokens.get(i + 3)) {
        (Some(&">"), _) => true,
        (Some(a), Some(b)) => ident(a) && ident(b),
        _ => false,
    }
}

/// Whether the `namespace` token at `i` starts a namespace declaration or a
/// using-directive: `namespace {`, `namespace a {`, `namespace a::b {` or
/// `using namespace a;`. `namespace` is a valid C identifier.
fn is_namespace_shape(tokens: &[&str], i: usize) -> bool {
    if i > 0 && tokens[i - 1] == "using" {
        return true;
    }
    if i > 0 && matches!(tokens[i - 1], "struct" | "union" | "enum") {
        return false;
    }
    let mut j = i + 1;
    while j < tokens.len() && tokens[j] != "{" {
        let t = tokens[j];
        let ident = t.chars().all(|c| c.is_alphanumeric() || c == '_');
        if !(ident || t == "::") {
            return false;
        }
        j += 1;
    }
    j < tokens.len()
}

/// `text` with every comment and string or character literal replaced by a
/// space, so a marker inside one is never seen. A literal ends at its closing
/// quote or at the end of its line.
fn strip_comments_and_literals(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|&n| n != '\n') {
                    chars.next();
                }
                out.push(' ');
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = '\0';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
                out.push(' ');
            }
            '"' | '\'' => {
                while let Some(&n) = chars.peek() {
                    if n == '\n' {
                        break;
                    }
                    chars.next();
                    if n == '\\' {
                        chars.next_if(|&e| e != '\n');
                    } else if n == c {
                        break;
                    }
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
}

/// The identifiers and punctuation of `code`, whitespace dropped; `::` is one
/// token so a lone `:` (an access specifier's) is told apart from it.
fn tokenize(code: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = code;
    while let Some(c) = rest.chars().next() {
        let len = if c.is_alphanumeric() || c == '_' {
            rest.find(|n: char| !(n.is_alphanumeric() || n == '_'))
                .unwrap_or(rest.len())
        } else if rest.starts_with("::") {
            2
        } else {
            c.len_utf8()
        };
        if !c.is_whitespace() {
            tokens.push(&rest[..len]);
        }
        rest = &rest[len..];
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_marker_is_found_in_code() {
        for code in [
            "namespace a { int f(void); }",
            "template <typename T> T id(T x);",
            "template<class T> struct box;",
            "template <> struct box<int>;",
            "template <int N> struct arr;",
            "struct S { int x; };\ntemplate <typename T> T id(T x);",
            "int a = std::max(1, 2);",
            "class Flag {\n public:\n  int Name() const;\n};",
            "struct S {\nprivate :\n  int x;\n};",
            "class C { protected: int y; };",
            "class D : public B {\n public:\n  int f();\n};",
            "class E final {\n public:\n  int f();\n};",
            "#ifndef BOX_H\n#define BOX_H\ntemplate<typename T> struct Box { void f(); };\n#endif\n",
        ] {
            assert!(has_cpp_marker(code), "{code}");
        }
    }

    #[test]
    fn plain_c_carries_no_marker() {
        for code in [
            "struct point { int x, y; };\nint add(int a, int b);\n",
            // C++ keywords used as C identifiers.
            "int new = 1; int class = 2; int template = 3;\n",
            "struct s { int public; };\n",
            // `namespace` as a C identifier.
            "void namespace(void) { target(); }\nint broken(;\n",
            "int namespace = 1;\n",
            // A label named like an access specifier, with no class or struct.
            "void f(void) { public: return; }\n",
            "int x = a ? b : c;\n",
            // A label named like an access specifier after a struct closed.
            "struct S { int x; };\nvoid f(void) { public: target(); }\nint broken(;\n",
            // A tag named `namespace`.
            "struct namespace { int x; };\nint broken(;\n",
            "union namespace { int x; };\n",
            // A comparison against an identifier named `template`.
            "int f(int limit) { if (template < limit) return 1; return 0; }\n",
            // A struct type use is not a class body.
            "void run(struct S *s) { public: ; int helper(int); helper(1); }\nint broken(;\n",
            // Include guards and directives add no marker.
            "#ifndef A_H\n#define A_H\n#define X a ? b : c\n#define T \\\n  template < a b\nint f(void);\n#endif\n",
        ] {
            assert!(!has_cpp_marker(code), "{code}");
        }
    }

    #[test]
    fn namespace_shapes_are_markers() {
        for code in [
            "namespace { int f(void); }",
            "namespace a::b { int f(void); }",
            "using namespace std;",
        ] {
            assert!(has_cpp_marker(code), "{code}");
        }
    }

    #[test]
    fn markers_in_comments_and_literals_are_ignored() {
        for code in [
            "// namespace foo { class A { public: }; }\nint f(void);\n",
            "/* template <typename T> std::vector */ int f(void);\n",
            "/* multi\n line namespace\n */ int g;\n",
            "const char *s = \"std::string namespace\";\n",
            "const char *e = \"escaped \\\" namespace\";\n",
            "char c = ':'; char d = '\\''; int namespace_x;\n",
            "struct s { int a; }; const char *p = \"public:\";\n",
        ] {
            assert!(!has_cpp_marker(code), "{code}");
        }
    }

    #[test]
    fn a_literal_never_runs_past_its_line() {
        // An unterminated quote ends at the newline, so the next line is code.
        assert!(has_cpp_marker("char c = 'x;\nnamespace a {}\n"));
        // A comment closing late still hides everything up to `*/`.
        assert!(!has_cpp_marker("/* a\nnamespace b\n*/ int c;\n"));
    }

    #[test]
    fn only_a_c_h_file_with_parse_errors_wants_the_pass() {
        let cpp = "class A { public: void f(); };";
        assert!(wants_cpp_graph("inc/a.h", "c", true, cpp));
        assert!(wants_cpp_graph("inc/A.H", "c", true, cpp));
        assert!(!wants_cpp_graph("inc/a.h", "c", false, cpp));
        assert!(!wants_cpp_graph("src/a.c", "c", true, cpp));
        assert!(!wants_cpp_graph("inc/a.hpp", "cpp", true, cpp));
        assert!(!wants_cpp_graph("inc/a.h", "c", true, "int f(void);"));
    }
}
