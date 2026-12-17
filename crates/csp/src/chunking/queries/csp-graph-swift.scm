; csp graph supplement (#132): call and import captures that the bundled
; tags query lacks. Compiled with the bundled `@reference.call` patterns into
; the graph query (`chunking::graph`); `@import` captures an import specifier.

(call_expression (simple_identifier) @name) @reference.call
(call_expression (navigation_expression suffix: (navigation_suffix suffix: (simple_identifier) @name))) @reference.call

(import_declaration (identifier) @import)

; The receiver of a member call, for qualifier narrowing.
(call_expression (navigation_expression target: (_) @qualifier suffix: (navigation_suffix suffix: (simple_identifier) @name))) @reference.call
