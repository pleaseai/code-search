; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

; An aliased use (`use a::b as c;`) imports its path, not the alias; the alias is
; captured separately below.
(use_declaration argument: (use_as_clause path: (_) @import))
(use_declaration argument: [(identifier) (scoped_identifier) (scoped_use_list) (use_list) (use_wildcard)] @import)
(mod_item name: (identifier) @import)

; An aliased use also records its alias identifier, so `c` resolves to `a::b`;
; `@import` stays the path alone.
(use_declaration argument: (use_as_clause path: (_) @import alias: (identifier) @alias))
; Receivers and scopes of calls, for qualifier narrowing. The `Foo::bar()` form
; (a scoped path as the callee) is first captured here.
(call_expression function: (field_expression value: (_) @qualifier field: (field_identifier) @name)) @reference.call
(call_expression function: (scoped_identifier path: (_) @qualifier name: (identifier) @name)) @reference.call
