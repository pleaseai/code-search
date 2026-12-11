; csp supplement (#131): definition forms the upstream keyword pattern recognises
; that this grammar's bundled tags query does not capture. Appended to the
; grammar's own query (`chunking::core::tags_query_source`).

(enum_declaration
  name: (identifier) @name) @definition.enum

(record_declaration
  name: (identifier) @name) @definition.class

(annotation_type_declaration
  name: (identifier) @name) @definition.interface
