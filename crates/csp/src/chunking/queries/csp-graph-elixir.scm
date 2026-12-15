; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(call
  target: (identifier) @_keyword
  (arguments . (alias) @import)
  (#match? @_keyword "^(alias|import|use|require)$"))
