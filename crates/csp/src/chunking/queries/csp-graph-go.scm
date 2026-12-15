; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_spec path: (interpreted_string_literal (interpreted_string_literal_content) @import))
(import_spec path: (raw_string_literal (raw_string_literal_content) @import))
