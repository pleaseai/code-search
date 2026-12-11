; Vendored verbatim from tree-sitter/tree-sitter-typescript `queries/tags.scm`
; (MIT, Copyright (c) 2017 Max Brunsfeld). Its `tree-sitter.json` runs this
; file together with tree-sitter-javascript's `tags.scm` for both the
; `typescript` and `tsx` grammars; the language pack bundles neither, so csp
; prepends the pack's JavaScript query (`chunking::core::tags_query_source`).

(function_signature
  name: (identifier) @name) @definition.function

(method_signature
  name: (property_identifier) @name) @definition.method

(abstract_method_signature
  name: (property_identifier) @name) @definition.method

(abstract_class_declaration
  name: (type_identifier) @name) @definition.class

(module
  name: (identifier) @name) @definition.module

(interface_declaration
  name: (type_identifier) @name) @definition.interface

(type_annotation
  (type_identifier) @name) @reference.type

(new_expression
  constructor: (identifier) @name) @reference.class
