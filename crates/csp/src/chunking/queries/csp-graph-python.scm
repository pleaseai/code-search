; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_statement name: (dotted_name) @import)
(import_statement name: (aliased_import name: (dotted_name) @import))
(import_from_statement module_name: (_) @import)

; Aliased imports: `import x as y` maps the alias to the module `x`;
; `from m import x as y` maps it to `m.x` (`@alias.path`, joined to the
; statement's module during extraction).
(import_statement name: (aliased_import name: (dotted_name) @import alias: (identifier) @alias))
(import_from_statement name: (aliased_import name: (dotted_name) @alias.path alias: (identifier) @alias))
; The receiver of a method call, for qualifier narrowing.
(call function: (attribute object: (_) @qualifier attribute: (identifier) @name)) @reference.call
