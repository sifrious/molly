//! The graph store's SQL schema, ported from `src/Knowledge/GraphSchema.php`.

/// The DDL PHP runs to create the graph tables, byte for byte: every `CREATE TABLE` and
/// `CREATE ... INDEX` statement in `GraphSchema.php`, in file order, with the same line breaks,
/// indentation and `;` separators. It is empty until the port lands.
pub const DDL: &str = "";
