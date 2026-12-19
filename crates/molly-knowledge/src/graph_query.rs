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

fn php_trim(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\0' | '\x0B'))
}

fn is_valid_relation(rel: &str) -> bool {
    let bytes = rel.as_bytes();
    if bytes.is_empty() || bytes.len() > 50 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

impl GraphQuery {
    /// Validates a query in the same order as the PHP constructor and returns the PHP
    /// exception message for the first failure.
    pub fn new(
        namespace: &str,
        version: &str,
        concept: &str,
        depth: i64,
        limit: i64,
        relations: &[&str],
    ) -> Result<Self, String> {
        if php_trim(concept).is_empty() {
            return Err("KNOWLEDGE_CONCEPT_REQUIRED: Enter a concept to query.".to_string());
        }
        if !(0..=3).contains(&depth) {
            return Err("KNOWLEDGE_DEPTH_INVALID: Depth must be between 0 and 3.".to_string());
        }
        if !(1..=40).contains(&limit) {
            return Err("KNOWLEDGE_LIMIT_INVALID: Limit must be between 1 and 40.".to_string());
        }
        if relations.len() > 20 {
            return Err(
                "KNOWLEDGE_RELATIONS_INVALID: Choose no more than 20 relationships.".to_string(),
            );
        }
        for &rel in relations {
            if !is_valid_relation(rel) {
                return Err(
                    "KNOWLEDGE_RELATION_INVALID: Relationship names use lowercase letters, numbers, and underscores."
                        .to_string(),
                );
            }
        }

        Ok(Self {
            namespace: namespace.to_string(),
            version: version.to_string(),
            concept: concept.to_string(),
            depth,
            limit,
            relations: relations.iter().map(|s| (*s).to_string()).collect(),
        })
    }
}
