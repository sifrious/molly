//! Bounded graph queries, ported from `src/Knowledge/GraphQuery.php`.

/// A validated knowledge-graph query. PHP's defaults are depth 2 and limit 20.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphQuery {
    pub namespace: String,
    pub version: String,
    pub concept: String,
    pub depth: i64,
    pub limit: i64,
    pub relations: Vec<String>,
}

impl GraphQuery {
    /// Validates a query in the same order as the PHP constructor and returns the PHP
    /// exception message for the first failure:
    ///
    /// 1. `concept` is empty after PHP `trim`, which strips only space, `\t`, `\n`, `\r`,
    ///    `\0` and `\x0B`, not other Unicode whitespace:
    ///    `KNOWLEDGE_CONCEPT_REQUIRED: Enter a concept to query.`
    /// 2. `depth` outside 0 to 3: `KNOWLEDGE_DEPTH_INVALID: Depth must be between 0 and 3.`
    /// 3. `limit` outside 1 to 40: `KNOWLEDGE_LIMIT_INVALID: Limit must be between 1 and 40.`
    /// 4. More than 20 relations:
    ///    `KNOWLEDGE_RELATIONS_INVALID: Choose no more than 20 relationships.`
    /// 5. A relation that does not match `\A[a-z][a-z0-9_]{0,49}\z` (ASCII only, 1 to 50
    ///    characters, no trailing newline):
    ///    `KNOWLEDGE_RELATION_INVALID: Relationship names use lowercase letters, numbers, and underscores.`
    ///
    /// On success every field is stored as given; the concept is not trimmed.
    pub fn new(
        _namespace: &str,
        _version: &str,
        _concept: &str,
        _depth: i64,
        _limit: i64,
        _relations: &[&str],
    ) -> Result<Self, String> {
        todo!("MME-9513: port GraphQuery::__construct")
    }
}
