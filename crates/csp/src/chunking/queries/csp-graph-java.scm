; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_declaration (scoped_identifier) @import .)
; A wildcard import keeps its `.*` so the resolver reads it as a package.
(import_declaration (scoped_identifier) (asterisk)) @import

; The receiver of a call, for qualifier narrowing; kept only when it is a
; plain path (`chunking::graph::plain_qualifier`).
(method_invocation object: (_) @qualifier name: (identifier) @name) @reference.call

; Receiver bindings, for receiver narrowing: typed locals and `var x = new A()`,
; parameters and fields. `var` itself is not a type and is dropped.
(local_variable_declaration type: (_) @binding.type declarator: (variable_declarator name: (identifier) @binding.name))
((local_variable_declaration type: (type_identifier) @_var declarator: (variable_declarator name: (identifier) @binding.name value: (object_creation_expression type: (_) @binding.type)))
  (#eq? @_var "var"))
(formal_parameter type: (_) @binding.type name: (identifier) @binding.name)
(field_declaration type: (_) @binding.type declarator: (variable_declarator name: (identifier) @binding.field))
; Lambda parameters without a type declare the name with an unknown type, so
; a field of that name does not type it. A lambda has no symbol: they land in
; the enclosing method's scope.
(lambda_expression parameters: (identifier) @binding.name)
(inferred_parameters (identifier) @binding.name)
