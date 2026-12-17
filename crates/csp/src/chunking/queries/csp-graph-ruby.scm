; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(call
  method: (identifier) @_require
  arguments: (argument_list . (string (string_content) @import))
  (#match? @_require "^require(_relative)?$"))

; The receiver of a call, for qualifier narrowing.
(call receiver: (_) @qualifier method: (identifier) @name) @reference.call
