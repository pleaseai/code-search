; csp graph supplement (#132): call and import captures that the bundled
; tags query lacks. Compiled with the bundled `@reference.call` patterns into
; the graph query (`chunking::graph`); `@import` captures an import specifier.

(call_expression function: (identifier) @name) @reference.call
(call_expression function: (field_expression field: (field_identifier) @name)) @reference.call

(preproc_include path: (string_literal (string_content) @import))
(preproc_include path: (system_lib_string) @import)

; The receiver of a member call, for qualifier narrowing.
(call_expression function: (field_expression argument: (_) @qualifier field: (field_identifier) @name)) @reference.call
