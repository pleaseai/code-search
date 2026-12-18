; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_header (identifier) @import)

; The receiver of a call, for qualifier narrowing; kept only when it is a
; plain path (`chunking::graph::plain_qualifier`). The grammar has no field
; names, so the receiver is the navigation expression's first child.
(call_expression (navigation_expression (_) @qualifier (navigation_suffix (simple_identifier) @name))) @reference.call
