; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_declaration (scoped_identifier) @import .)
; A wildcard import keeps its `.*` so the resolver reads it as a package.
(import_declaration (scoped_identifier) (asterisk)) @import

; The receiver of a call, for qualifier narrowing; kept only when it is a
; plain path (`chunking::graph::plain_qualifier`).
(method_invocation object: (_) @qualifier name: (identifier) @name) @reference.call
