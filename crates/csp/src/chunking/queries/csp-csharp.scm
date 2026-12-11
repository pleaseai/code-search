; csp supplement (#131): definition forms the upstream keyword pattern recognises
; that this grammar's bundled tags query does not capture. Appended to the
; grammar's own query (`chunking::core::tags_query_source`).

(struct_declaration
  name: (identifier) @name) @definition.struct

(enum_declaration
  name: (identifier) @name) @definition.enum

(record_declaration
  name: (identifier) @name) @definition.class

; Only the qualified form: the bundled query already captures
; `namespace_declaration name: (identifier)` as `definition.module`.
(namespace_declaration
  name: (qualified_name) @name) @definition.namespace

(file_scoped_namespace_declaration
  name: (_) @name) @definition.namespace
