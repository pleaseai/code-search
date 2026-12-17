; csp graph supplement (#132): call and import captures that the bundled
; tags query lacks. Compiled with the bundled `@reference.call` patterns into
; the graph query (`chunking::graph`); `@import` captures an import specifier.

(invocation_expression function: (identifier) @name) @reference.call
(invocation_expression function: (generic_name (identifier) @name)) @reference.call
(invocation_expression function: (member_access_expression name: (identifier) @name)) @reference.call
(invocation_expression function: (member_access_expression name: (generic_name (identifier) @name))) @reference.call
(invocation_expression function: (conditional_access_expression (member_binding_expression name: (identifier) @name))) @reference.call
(invocation_expression function: (conditional_access_expression (member_binding_expression name: (generic_name (identifier) @name)))) @reference.call
(object_creation_expression type: (identifier) @name) @reference.call
(object_creation_expression type: (qualified_name name: (identifier) @name)) @reference.call
(object_creation_expression type: (generic_name (identifier) @name)) @reference.call

(using_directive (qualified_name) @import)
(using_directive . (identifier) @import .)

; The receiver of a call, for qualifier narrowing.
(invocation_expression function: (member_access_expression expression: _ @qualifier name: (identifier) @name)) @reference.call
(invocation_expression function: (member_access_expression expression: _ @qualifier name: (generic_name (identifier) @name))) @reference.call
(invocation_expression function: (conditional_access_expression condition: _ @qualifier (member_binding_expression name: (identifier) @name))) @reference.call
(invocation_expression function: (conditional_access_expression condition: _ @qualifier (member_binding_expression name: (generic_name (identifier) @name)))) @reference.call

; Receiver bindings, for receiver narrowing: typed locals and `var x = new A()`,
; parameters, fields and properties. `var` itself is not a type and is dropped.
(local_declaration_statement (variable_declaration type: (_) @binding.type (variable_declarator name: (identifier) @binding.name)))
(local_declaration_statement (variable_declaration type: (implicit_type) (variable_declarator name: (identifier) @binding.name (object_creation_expression type: (_) @binding.type))))
(parameter type: (_) @binding.type name: (identifier) @binding.name)
(field_declaration (variable_declaration type: (_) @binding.type (variable_declarator name: (identifier) @binding.field)))
(property_declaration type: (_) @binding.type name: (identifier) @binding.field)
; Implicitly typed lambda parameters declare the name with an unknown type, so
; a field of that name does not type it. A lambda has no symbol: they land in
; the enclosing method's scope.
(lambda_expression parameters: (implicit_parameter) @binding.name)
(lambda_expression parameters: (parameter_list (parameter !type name: (identifier) @binding.name)))
