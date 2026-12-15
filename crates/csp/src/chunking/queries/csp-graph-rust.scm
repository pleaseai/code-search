; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

; An aliased use (`use a::b as c;`) imports its path, not the alias.
(use_declaration argument: (use_as_clause path: (_) @import))
(use_declaration argument: [(identifier) (scoped_identifier) (scoped_use_list) (use_list) (use_wildcard)] @import)
(mod_item name: (identifier) @import)
