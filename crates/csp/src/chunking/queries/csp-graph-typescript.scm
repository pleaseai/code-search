; csp graph supplement (#132): import captures; the bundled tags query
; already captures calls. `@import` captures an import specifier.

(import_statement source: (string (string_fragment) @import))
(export_statement source: (string (string_fragment) @import))
(call_expression
  function: (identifier) @_require
  arguments: (arguments . (string (string_fragment) @import))
  (#eq? @_require "require"))
(call_expression
  function: (import)
  arguments: (arguments . (string (string_fragment) @import)))

; Aliased imports: `import { x as y } from 'm'` and `import * as y from 'm'`.
(import_statement
  (import_clause (named_imports (import_specifier alias: (identifier) @alias)))
  source: (string (string_fragment) @import))
(import_statement
  (import_clause (namespace_import (identifier) @alias))
  source: (string (string_fragment) @import))
; A default import (`import z from 'm'`) binds `z` to the module too.
(import_statement
  (import_clause (identifier) @alias)
  source: (string (string_fragment) @import))
; The receiver of a method call, for qualifier narrowing.
(call_expression function: (member_expression object: _ @qualifier property: (property_identifier) @name)) @reference.call

; Receiver bindings, for receiver narrowing: annotated locals and parameters,
; `const x = new A()`, class fields and parameter properties
; (`constructor(private repo: A)`).
(variable_declarator name: (identifier) @binding.name type: (type_annotation (_) @binding.type))
(variable_declarator name: (identifier) @binding.name !type value: (new_expression constructor: (_) @binding.type))
(required_parameter pattern: (identifier) @binding.name type: (type_annotation (_) @binding.type))
(optional_parameter pattern: (identifier) @binding.name type: (type_annotation (_) @binding.type))
(required_parameter (accessibility_modifier) pattern: (identifier) @binding.field type: (type_annotation (_) @binding.type))
(public_field_definition name: (property_identifier) @binding.field type: (type_annotation (_) @binding.type))
(public_field_definition name: (property_identifier) @binding.field !type value: (new_expression constructor: (_) @binding.type))
; Untyped parameters (no `@binding.type`) declare the name with an unknown
; type, so an outer binding of it does not type the parameter.
(required_parameter pattern: (identifier) @binding.name !type)
(optional_parameter pattern: (identifier) @binding.name !type)
(arrow_function parameter: (identifier) @binding.name)
; A rest parameter holds an array, whatever its element type.
(required_parameter pattern: (rest_pattern (identifier) @binding.name))
