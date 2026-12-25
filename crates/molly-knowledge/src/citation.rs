//! Learning-path citations, ported from `src/Knowledge/LearningCitation.php`.

use serde_json::{Map, Value};

/// A citation of a file, optionally at a revision and a line range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearningCitation {
    pub path: String,
    pub revision_ref: Option<String>,
    pub line_start: Option<i64>,
    pub line_end: Option<i64>,
}

fn php_to_string(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "1".to_string(),
        Some(Value::Bool(false)) => String::new(),
        Some(Value::Number(n)) => n.to_string(),
        Some(_) => String::new(),
    }
}

fn php_opt_i64(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) if !n.is_f64() => n.as_i64(),
        _ => None,
    }
}

impl LearningCitation {
    /// The PHP `toArray` shape, with keys in this order: `path`, `revisionRef`,
    /// `lineStart`, `lineEnd`. `None` becomes JSON null.
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("path".to_string(), Value::String(self.path.clone()));
        map.insert(
            "revisionRef".to_string(),
            match &self.revision_ref {
                Some(s) => Value::String(s.clone()),
                None => Value::Null,
            },
        );
        map.insert(
            "lineStart".to_string(),
            match self.line_start {
                Some(n) => Value::Number(n.into()),
                None => Value::Null,
            },
        );
        map.insert(
            "lineEnd".to_string(),
            match self.line_end {
                Some(n) => Value::Number(n.into()),
                None => Value::Null,
            },
        );
        Value::Object(map)
    }

    /// Mirrors `LearningCitation::fromArray` on a decoded JSON object.
    pub fn from_value(data: &Value) -> Self {
        let obj = data.as_object();
        let path = php_to_string(obj.and_then(|m| m.get("path")));
        let revision_ref = obj
            .and_then(|m| m.get("revisionRef"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let line_start = php_opt_i64(obj.and_then(|m| m.get("lineStart")));
        let line_end = php_opt_i64(obj.and_then(|m| m.get("lineEnd")));
        Self {
            path,
            revision_ref,
            line_start,
            line_end,
        }
    }
}
