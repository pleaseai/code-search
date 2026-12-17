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
