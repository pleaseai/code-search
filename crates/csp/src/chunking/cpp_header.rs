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
/// carries a C++ marker: `namespace`, `template <`, `::`, a `class` definition
/// (`class A {` or `class A : public B`), or a `struct` body holding an access
/// specifier (`public:`, `private:`, `protected:`) that is not a bit-field.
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
            // `class` is a valid C tag name (`struct class { ... }`), and
            // that `class` never opens a head of its own.
            "class" if i > 0 && matches!(tokens[i - 1], "struct" | "union" | "enum") => {}
            "class" | "struct" => match definition_head_end(&tokens, i) {
                // `class` is a valid C identifier, but `class A {` and
                // `class A : public B` are not C.
                Some(j)
                    if token == "class"
                        && (tokens[j] == "{"
                            || matches!(
                                tokens.get(j + 1),
                                Some(&("public" | "private" | "protected" | "virtual"))
                            )) =>
                {
                    return true;
                }
                Some(_) => head = true,
                None => {}
            },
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
            // A C bit-field named `public` (`unsigned public : 3;`) is not
            // one: it follows a field type (or a `,` in a declarator list)
            // and its width is a single token ended by `;` or `,`.
            "public" | "private" | "protected"
                if next == Some(":")
                    && bodies.last() == Some(&depth)
                    && !is_bit_field(&tokens, i) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Whether the `public`/`private`/`protected` token at `i` (followed by `:`)
/// names a bit-field: it comes after a field type or a `,`, and its width is
/// one token ended by `;` or `,`. An access specifier comes after `{`, `;`,
/// `}`, `:` or a macro call's `)`, and may be followed by a member macro
/// (`public: API_MEMBERS;`).
fn is_bit_field(tokens: &[&str], i: usize) -> bool {
    let after_type = i > 0
        && (tokens[i - 1] == ","
            || tokens[i - 1]
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_'));
    after_type && matches!(tokens.get(i + 3), Some(&(";" | ",")))
}

/// The index of the `{` or base-clause `:` when the `class`/`struct` token at
/// `i` opens a definition: optional attributes (`alignas(16)`,
/// `[[nodiscard]]`, `__attribute__((packed))`, `__declspec(dllexport)`), an
/// optional name, an optional `final`, then `{` or `:`. A type use such as
/// `struct S *s` is not one.
fn definition_head_end(tokens: &[&str], i: usize) -> Option<usize> {
    let ident = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_');
    let mut j = skip_attributes(tokens, i + 1);
    if tokens.get(j).is_some_and(|t| ident(t)) {
        j += 1;
        if tokens.get(j) == Some(&"final") {
            j += 1;
        }
    }
    matches!(tokens.get(j), Some(&"{" | &":")).then_some(j)
}

/// The index past the attributes starting at `j`: each `[[ ... ]]` group and
/// each `alignas`, `__attribute__` or `__declspec` with its parenthesized
/// argument.
fn skip_attributes(tokens: &[&str], mut j: usize) -> usize {
    loop {
        let (open, close) = match (tokens.get(j), tokens.get(j + 1)) {
            (Some(&"["), Some(&"[")) => ("[", "]"),
            (Some(&("alignas" | "__attribute__" | "__declspec")), Some(&"(")) => {
                j += 1;
                ("(", ")")
            }
            _ => return j,
        };
        let mut depth = 0usize;
        while let Some(&t) = tokens.get(j) {
            j += 1;
            if t == open {
                depth += 1;
            } else if t == close {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
        }
    }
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
    // A parameter pack (`typename... Args`) tokenizes its ellipsis as `. . .`.
    let ellipsis = tokens.get(i + 3..i + 6) == Some(&[".", ".", "."][..]);
    match (tokens.get(i + 2), tokens.get(i + 3)) {
        (Some(&">"), _) => true,
        (Some(a), Some(b)) => ident(a) && (ident(b) || ellipsis),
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
                // Outside a directive, keep the comment's line breaks, so a
                // directive after a multi-line comment still starts its own
                // line. Inside one, the comment is a single space and the
                // directive goes on past it, as the preprocessor reads it.
                let keep_lines = !in_directive(&out);
                let mut last = '\0';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    if n == '\n' && keep_lines {
                        out.push('\n');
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

/// Whether the last line of `code` belongs to a preprocessor directive: it
/// starts with `#`, or continues (backslash-newline) a line that does.
fn in_directive(code: &str) -> bool {
    let mut lines = code.rsplit('\n');
    if lines
        .next()
        .is_some_and(|l| l.trim_start().starts_with('#'))
    {
        return true;
    }
    for line in lines {
        if !line.trim_end_matches('\r').ends_with('\\') {
            return false;
        }
        if line.trim_start().starts_with('#') {
            return true;
        }
    }
    false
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
            // Attributes between the class key and the name.
            "class alignas(16) Flag {\n public:\n  void Name();\n};",
            "struct [[nodiscard]] R { private: int x; };",
            "class __declspec(dllexport) W : public B { protected: int y; };",
            // A class definition with no access specifier.
            "class Foo { void f() {} };",
            "class Foo : virtual Base { void f(); };",
            // A template parameter pack.
            "template <typename... Args> void f(Args... a) { target(); }",
            "template <class...> struct list;",
            // An access specifier after a macro with no semicolon.
            "struct S { DISALLOW_COPY(S) public: int f(); };",
            "#define API\nstruct Widget { API public: void f(); };\n",
            // An access specifier followed by a member macro.
            "struct S { public: API_MEMBERS; void f() { target(); } };",
            "struct S { int x; private: FIELDS, f(); };",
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
            // A directive after a multi-line comment still starts its line.
            "int x; /* note\n*/ #define CPP std::string\nint broken(;\n",
            // Bit-fields named like access specifiers or typed `class`.
            "struct flags { unsigned public : 1; unsigned private: 2; };\nint broken(;\n",
            "struct flags { unsigned public : 1, private : 2, protected : WIDTH; };\nint broken(;\n",
            "typedef int class;\nstruct S { class c : 3; };\nint broken(;\n",
            // A member access on an identifier named `template`.
            "int f(struct S s) { return g(template < s.x); }\n",
            // C tags named `class`.
            "struct class { int x; };\nint broken(;\n",
            "enum class { A, B };\nint broken(;\n",
            // A multi-line comment inside a directive keeps the directive going.
            "#define DECL /* doc\n */ ns::T\nint f(void);\nint broken(;\n",
            "#define CPP /* note\n*/ namespace n { int helper(void); }\nint broken(;\n",
            "#define X \\\n  a /* c\n */ ::b\nint broken(;\n",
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
