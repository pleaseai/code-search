; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

; An aliased use (`use a::b as c;`) imports its path, not the alias; the alias is
; captured separately below.
(use_declaration argument: (use_as_clause path: (_) @import))
(use_declaration argument: [(identifier) (scoped_identifier) (scoped_use_list) (use_list) (use_wildcard)] @import)
(mod_item name: (identifier) @import)

; An aliased use also records its alias, so `c` resolves to `a::b`, nested
; (`use a::{b as c};`) or not. Extraction prepends the paths of the enclosing
; `scoped_use_list`s to `@alias.path`.
(use_as_clause path: (_) @alias.path alias: (identifier) @alias)
; Receivers and scopes of calls, for qualifier narrowing. The `Foo::bar()` form
; (a scoped path as the callee) is first captured here.
(call_expression function: (field_expression value: (_) @qualifier field: (field_identifier) @name)) @reference.call
(call_expression function: (scoped_identifier path: (_) @qualifier name: (identifier) @name)) @reference.call

; Receiver bindings, for receiver narrowing: `let x: A`, `let x = A::new(..)`
; (the segment before a constructor-like function: `new`, `default`, `from`,
; `new_*`, `with_*`; any other associated function may return another type),
; `let x = A { .. }`, parameters and struct fields.
(let_declaration pattern: (identifier) @binding.name type: (_) @binding.type)
((let_declaration pattern: (identifier) @binding.name !type value: (call_expression function: (scoped_identifier path: (_) @binding.type name: (identifier) @_ctor)))
  (#match? @_ctor "^(new|default|from|new_.+|with_.+)$"))
(let_declaration pattern: (identifier) @binding.name !type value: (struct_expression name: (_) @binding.type))
(parameter pattern: (identifier) @binding.name type: (_) @binding.type)
(field_declaration name: (field_identifier) @binding.field type: (_) @binding.type)
; Closure parameters without a type declare the name with an unknown type, so
; an outer binding of it does not type the parameter. A closure has no symbol:
; they land in the enclosing function's scope.
(closure_parameters (identifier) @binding.name)
