//! A normalized parameter signature for a C++ function declarator (#301).
//!
//! The graph resolver pairs a declaration with the definition of the same
//! overload. Equality is the whole contract: two declarators give the same
//! string exactly when their parameter types and trailing `const` / `&` / `&&`
//! qualifiers agree. Parameter names, default values, comments, spacing, a
//! top-level `const` / `volatile` on a by-value parameter and a lone `(void)`
//! do not count. A parameter list with a syntax error gives
//! `None`, so a macro-mangled list never yields a wrong signature.

use tree_sitter::Node;

/// Depth guard for the declarator walks (pathological or hostile input).
const MAX_DEPTH: usize = 64;

/// The signature of the function declared by `def`: a `function_declarator`,
/// or a node (a `function_definition`) that holds one under its `declarator`
/// field. `None` when there is no function declarator or its parameter list
/// has a syntax error.
pub(super) fn cpp_signature(def: Node, src: &[u8]) -> Option<String> {
    let declarator = function_declarator(def)?;
    let params = declarator.child_by_field_name("parameters")?;
    if params.has_error() {
        return None;
    }
    let mut entries: Vec<String> = Vec::new();
    let mut cursor = params.walk();
    for child in params.children(&mut cursor) {
        match child.kind() {
            "parameter_declaration"
            | "optional_parameter_declaration"
            | "variadic_parameter_declaration" => {
                let mut tokens = Vec::new();
                collect(child, None, src, &mut tokens);
                entries.push(tokens.join(" "));
            }
            "..." => entries.push("...".to_string()),
            _ => {}
        }
    }
    // `f(void)` declares the same function as `f()`.
    if entries.len() == 1 && entries[0] == "void" {
        entries.clear();
    }
    let mut signature = format!("({})", entries.join(","));
    let mut cursor = declarator.walk();
    for child in declarator.children(&mut cursor) {
        if matches!(child.kind(), "type_qualifier" | "ref_qualifier") {
            signature.push(' ');
            signature.push_str(child.utf8_text(src).ok()?);
        }
    }
    Some(signature)
}

/// `def` itself when it is a `function_declarator`, else the first one found
/// through the `declarator` field (a function definition's pointer or
/// reference wrappers included).
fn function_declarator(def: Node) -> Option<Node> {
    let mut node = def;
    for _ in 0..MAX_DEPTH {
        if node.kind() == "function_declarator" {
            return Some(node);
        }
        node = inner_declarator(node)?;
    }
    None
}

/// The declarator nested in `node`: its `declarator` field, or its first named
/// child that is not a qualifier or comment (reference and variadic
/// declarators have no field).
fn inner_declarator(node: Node) -> Option<Node> {
    node.child_by_field_name("declarator").or_else(|| {
        let mut cursor = node.walk();
        let found = node.named_children(&mut cursor).find(|c| {
            !matches!(
                c.kind(),
                "type_qualifier" | "comment" | "attribute_declaration"
            )
        });
        found
    })
}

/// The identifier a parameter declares, or `None` for an abstract declarator
/// (an unnamed parameter).
fn parameter_name(param: Node) -> Option<Node> {
    let mut node = param.child_by_field_name("declarator")?;
    for _ in 0..MAX_DEPTH {
        if matches!(node.kind(), "identifier" | "field_identifier") {
            return Some(node);
        }
        if node.kind().starts_with("abstract_") {
            return None;
        }
        node = inner_declarator(node)?;
    }
    None
}

/// Push the leaf tokens under `node`, leaving out comments, the node `skip`
/// (the parameter name) and a default value with its `=`. A nested parameter
/// (a function-pointer parameter's own list) drops its own name too.
fn collect(node: Node, skip: Option<usize>, src: &[u8], out: &mut Vec<String>) {
    if node.kind() == "comment" || skip == Some(node.id()) {
        return;
    }
    if node.child_count() == 0 {
        if let Ok(text) = node.utf8_text(src) {
            out.push(text.to_string());
        }
        return;
    }
    let skip = if matches!(
        node.kind(),
        "parameter_declaration"
            | "optional_parameter_declaration"
            | "variadic_parameter_declaration"
    ) {
        parameter_name(node).map(|n| n.id())
    } else {
        skip
    };
    let optional = node.kind() == "optional_parameter_declaration";
    let default = node.child_by_field_name("default_value").map(|d| d.id());
    // A top-level `const` / `volatile` on a by-value parameter does not change
    // the function type; one under a pointer, reference or array does.
    let by_value = matches!(
        node.kind(),
        "parameter_declaration" | "optional_parameter_declaration"
    ) && node
        .child_by_field_name("declarator")
        .is_none_or(|d| d.kind() == "identifier");
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if optional && (Some(child.id()) == default || child.kind() == "=") {
            continue;
        }
        if child.kind() == "attribute_declaration" || (by_value && child.kind() == "type_qualifier")
        {
            continue;
        }
        collect(child, skip, src, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signature of every function in `src`, in source order. Reads the
    /// first `function_declarator` of each declaration or definition.
    fn signatures(src: &str) -> Vec<Option<String>> {
        let lang = crate::chunking::core::language_for("cpp").expect("cpp grammar");
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&lang).unwrap();
        let tree = parser.parse(src, None).unwrap();
        let mut found = Vec::new();
        let mut cursor = tree.walk();
        for top in tree.root_node().children(&mut cursor) {
            if matches!(top.kind(), "declaration" | "function_definition") {
                found.push(cpp_signature(top, src.as_bytes()));
            }
        }
        found
    }

    fn sig(src: &str) -> Option<String> {
        let all = signatures(src);
        assert_eq!(all.len(), 1, "one function in {src:?}");
        all.into_iter().next().unwrap()
    }

    fn same(a: &str, b: &str) {
        let (x, y) = (sig(a), sig(b));
        assert!(x.is_some(), "{a:?} has a signature");
        assert_eq!(x, y, "{a:?} vs {b:?}");
    }

    fn differ(a: &str, b: &str) {
        let (x, y) = (sig(a), sig(b));
        assert!(x.is_some() && y.is_some(), "{a:?} / {b:?} have signatures");
        assert_ne!(x, y, "{a:?} vs {b:?}");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_ignores_names_defaults_spacing_and_comments() {
        same("void f(int a, char b);", "void f(int, char);");
        same("void f(int a = 3);", "void f(int);");
        same("void f(const char* s = \"x\");", "void f( const char *s );");
        same("void f(int /*n*/);", "void f(int);");
        same("void f(int a, // first\n int b);", "void f(int, int);");
        same("void f(int a) { }", "void f(int);");
        same("int* f(int a) { return 0; }", "int* f(int);");
        same("void f(int n);", "void f(const int n) {}");
        same("void f(int);", "void f(int const);");
        same("void f(volatile int n);", "void f(int);");
        same("void f([[maybe_unused]] int n);", "void f(int);");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_keeps_const_under_a_pointer_reference_or_array() {
        differ("void f(const int* p);", "void f(int* p);");
        differ("void f(const int& r);", "void f(int& r);");
        differ("void f(const int p[]);", "void f(int p[]);");
        differ("void f(const int*);", "void f(int*);");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_reads_void_as_no_parameters() {
        same("void f(void);", "void f();");
        differ("void f(void*);", "void f();");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_keeps_a_parameter_pack_and_drops_only_its_name() {
        same("void f(Args&&... args);", "void f(Args&&...);");
        differ("void f(Args&&... args);", "void f(Args&& args);");
        differ("void f(Args&&...);", "void f();");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_matches_unnamed_array_and_function_pointer_parameters() {
        same("void f(int a[]);", "void f(int[]);");
        same("void f(int (*cb)(int x));", "void f(int (*)(int));");
        differ("void f(int (*cb)(int));", "void f(int (*cb)(char));");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_tells_overloads_apart() {
        differ("void f(int);", "void f(const char*);");
        differ("void f(size_t);", "void f(std::size_t);");
        differ("void f(int);", "void f(int, int);");
        differ("void f(int);", "void f(int, ...);");
        differ("void f(int);", "void f(int&);");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_counts_trailing_qualifiers() {
        differ("void f(int);", "void f(int) const;");
        differ("void f(int);", "void f(int) &;");
        differ("void f(int) const;", "void f(int) &;");
        differ("void f(int) &;", "void f(int) &&;");
        same("void f(int) const noexcept;", "void f(int) const;");
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_reads_a_qualified_out_of_line_definition() {
        same("void A::f(int n) const { }", "void f(int) const;");
        same(
            "int& A::f(int n) { static int x; return x; }",
            "int& f(int);",
        );
    }

    #[test]
    #[ignore = "downloads tree-sitter grammars from GitHub releases"]
    fn cpp_signature_is_none_for_a_list_with_a_syntax_error() {
        assert_eq!(sig("void f(int, FOO(x) y);"), None);
    }
}
