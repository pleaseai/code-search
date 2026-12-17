; csp graph supplement (#132): call and import captures that the bundled
; tags query lacks. Compiled with the bundled `@reference.call` patterns into
; the graph query (`chunking::graph`); `@import` captures an import specifier.

(call_expression function: (identifier) @name) @reference.call
(call_expression function: (field_expression field: (field_identifier) @name)) @reference.call
(call_expression function: (qualified_identifier name: (identifier) @name)) @reference.call
(call_expression function: (template_function name: (identifier) @name)) @reference.call
(call_expression function: (qualified_identifier name: (template_function name: (identifier) @name))) @reference.call

(preproc_include path: (string_literal (string_content) @import))
(preproc_include path: (system_lib_string) @import)

; The receiver or scope of a call, for qualifier narrowing.
(call_expression function: (field_expression argument: (_) @qualifier field: (field_identifier) @name)) @reference.call
(call_expression function: (qualified_identifier scope: (_) @qualifier name: (identifier) @name)) @reference.call
(call_expression function: (qualified_identifier scope: (_) @qualifier name: (template_function name: (identifier) @name))) @reference.call
; A nested scope (`ns::Foo::bar`) parses as a qualified name in the name
; field; the qualifier node is the whole callee and extraction strips the name.
(call_expression function: (qualified_identifier name: (qualified_identifier name: (identifier) @name)) @qualifier) @reference.call
(call_expression function: (qualified_identifier name: (qualified_identifier name: (qualified_identifier name: (identifier) @name))) @qualifier) @reference.call
; A nested templated call (`ns::Foo::make<T>()`) takes the inner scope as its
; qualifier, so the template arguments stay out of it.
(call_expression function: (qualified_identifier name: (qualified_identifier scope: (_) @qualifier name: (template_function name: (identifier) @name)))) @reference.call

; Receiver bindings, for receiver narrowing: declarations (`A x;`, `A* x;`,
; `A x(..)`, `A* x = new A`), `auto x = A(..)` / `auto x = new A(..)`,
; parameters and class fields. `auto` itself is not a type and is dropped. A
; factory call (`auto x = make_widget()`) binds the callee's name, which owns
; no candidate, so the call falls back to qualifier narrowing.
(declaration type: (_) @binding.type declarator: (identifier) @binding.name)
(declaration type: (_) @binding.type declarator: (pointer_declarator declarator: (identifier) @binding.name))
(declaration type: (_) @binding.type declarator: (init_declarator declarator: (identifier) @binding.name))
(declaration type: (_) @binding.type declarator: (init_declarator declarator: (pointer_declarator declarator: (identifier) @binding.name)))
(declaration type: (_) @binding.type declarator: (init_declarator declarator: (reference_declarator (identifier) @binding.name)))
(declaration type: (placeholder_type_specifier) declarator: (init_declarator declarator: (identifier) @binding.name value: (call_expression function: [(identifier) (qualified_identifier) (template_function)] @binding.type)))
(declaration type: (placeholder_type_specifier) declarator: (init_declarator declarator: (_ (identifier) @binding.name) value: (new_expression type: (_) @binding.type)))
(declaration type: (placeholder_type_specifier) declarator: (init_declarator declarator: (identifier) @binding.name value: (new_expression type: (_) @binding.type)))
; A function symbol spans only its declarator, so the calls in its body belong
; to the enclosing class or file; `@binding.scope` puts a parameter there too.
(function_definition declarator: (function_declarator parameters: (parameter_list (parameter_declaration type: (_) @binding.type declarator: (identifier) @binding.name)))) @binding.scope
(function_definition declarator: (function_declarator parameters: (parameter_list (parameter_declaration type: (_) @binding.type declarator: (pointer_declarator declarator: (identifier) @binding.name))))) @binding.scope
(function_definition declarator: (function_declarator parameters: (parameter_list (parameter_declaration type: (_) @binding.type declarator: (reference_declarator (identifier) @binding.name))))) @binding.scope
(field_declaration type: (_) @binding.type declarator: (field_identifier) @binding.field)
(field_declaration type: (_) @binding.type declarator: (pointer_declarator declarator: (field_identifier) @binding.field))
