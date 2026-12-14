; csp supplement (#131): definition forms the upstream keyword pattern recognises
; that this grammar's bundled tags query does not capture. Appended to the
; grammar's own query (`chunking::core::tags_query_source`).

(type_alias_declaration
  name: (type_identifier) @name) @definition.type

(enum_declaration
  name: (identifier) @name) @definition.enum

(internal_module
  name: (_) @name) @definition.namespace
