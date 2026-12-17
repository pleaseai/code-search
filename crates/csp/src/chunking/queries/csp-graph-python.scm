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

; Receiver bindings, for receiver narrowing: `x = A(..)` (a plain or dotted
; callee), annotated `x: A`, typed parameters, and `self.x = A(..)` /
; `self.x: A` as fields of the enclosing class.
(assignment left: (identifier) @binding.name !type right: (call function: [(identifier) (attribute)] @binding.type))
(assignment left: (identifier) @binding.name type: (type) @binding.type)
(typed_parameter (identifier) @binding.name type: (type) @binding.type)
(typed_default_parameter name: (identifier) @binding.name type: (type) @binding.type)
((assignment left: (attribute object: (identifier) @_self attribute: (identifier) @binding.field) !type right: (call function: [(identifier) (attribute)] @binding.type))
  (#eq? @_self "self"))
((assignment left: (attribute object: (identifier) @_self attribute: (identifier) @binding.field) type: (type) @binding.type)
  (#eq? @_self "self"))
; Untyped parameters (no `@binding.type`) declare the name with an unknown
; type, so an outer binding of it does not type the parameter. `self` and
; `cls` are receivers, not parameters to shadow; a lambda's parameters land in
; the enclosing function's scope.
((parameters (identifier) @binding.name)
  (#not-any-of? @binding.name "self" "cls"))
(default_parameter name: (identifier) @binding.name)
(lambda_parameters (identifier) @binding.name)
; `*args` and `**kwargs` hold a tuple and a dict, whatever their annotation.
(list_splat_pattern (identifier) @binding.name)
(dictionary_splat_pattern (identifier) @binding.name)
