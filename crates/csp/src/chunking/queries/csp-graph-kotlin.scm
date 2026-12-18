; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_header (identifier) @import)

; The receiver of a call, for qualifier narrowing; kept only when it is a
; plain path (`chunking::graph::plain_qualifier`). The grammar has no field
; names, so the receiver is the navigation expression's first child.
(call_expression (navigation_expression (_) @qualifier (navigation_suffix (simple_identifier) @name))) @reference.call

; Receiver bindings, for receiver narrowing: typed locals and `val x = A(..)`
; (a capitalized callee), parameters of a function (a secondary constructor
; has no symbol, so its parameters are not matched), primary-constructor and
; class-body properties as fields, and top-level properties. Properties are
; told apart by their parent: a class body, a block or the file.
(statements (property_declaration (variable_declaration (simple_identifier) @binding.name . (_) @binding.type)))
((statements (property_declaration (variable_declaration (simple_identifier) @binding.name .) (call_expression . (simple_identifier) @binding.type)))
  (#match? @binding.type "^[A-Z]"))
(source_file (property_declaration (variable_declaration (simple_identifier) @binding.name . (_) @binding.type)))
((source_file (property_declaration (variable_declaration (simple_identifier) @binding.name .) (call_expression . (simple_identifier) @binding.type)))
  (#match? @binding.type "^[A-Z]"))
(class_body (property_declaration (variable_declaration (simple_identifier) @binding.field . (_) @binding.type)))
((class_body (property_declaration (variable_declaration (simple_identifier) @binding.field .) (call_expression . (simple_identifier) @binding.type)))
  (#match? @binding.type "^[A-Z]"))
(class_parameter (binding_pattern_kind) (simple_identifier) @binding.field . (_) @binding.type)
(function_declaration (function_value_parameters (parameter (simple_identifier) @binding.name . (_) @binding.type)))
; Lambda parameters without a type declare the name with an unknown type, so
; a field of that name does not type it. A lambda has no symbol: they land in
; the enclosing function's scope.
(lambda_parameters (variable_declaration (simple_identifier) @binding.name .))
(lambda_parameters (variable_declaration (simple_identifier) @binding.name . (_) @binding.type))
