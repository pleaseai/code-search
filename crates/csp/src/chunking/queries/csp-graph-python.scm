; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_statement name: (dotted_name) @import)
(import_statement name: (aliased_import name: (dotted_name) @import))
(import_from_statement module_name: (_) @import)

; Aliased imports: `import x as y` and `from m import x as y` (the alias maps
; to the module specifier).
(import_statement name: (aliased_import name: (dotted_name) @import alias: (identifier) @alias))
(import_from_statement module_name: (_) @import name: (aliased_import alias: (identifier) @alias))
; The receiver of a method call, for qualifier narrowing.
(call function: (attribute object: (_) @qualifier attribute: (identifier) @name)) @reference.call
