//! The graph store's SQL schema, ported from `src/Knowledge/GraphSchema.php`.

/// The string that `GraphSchema::ddl()` in `src/Knowledge/GraphSchema.php` returns, byte for
/// byte. That is a nowdoc whose closing marker is indented 12 spaces, so PHP strips 12 leading
/// spaces from every line, and the string has no trailing newline. The `schema_metadata` row
/// insert in `apply()` is not part of the DDL. It is empty until the port lands.
// molly-queue: stub, not ported yet
pub const DDL: &str = "";
