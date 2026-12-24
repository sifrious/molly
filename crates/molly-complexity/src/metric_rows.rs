//! Port of `src/Complexity/Support/MetricRows.php`: a probe's metrics as flat label and value
//! rows for the terminal.

use molly_phpjson::{Array, Key, Value};

use crate::php_text::headline;

/// The most rows printed for one list before the rest is counted.
pub const MAX_LIST_ROWS: usize = 10;

/// One display row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricRow {
    pub label: String,
    pub value: String,
    pub indent: bool,
}

/// Build the rows for a metrics array.
#[must_use]
pub fn build_metric_rows(metrics: &Array) -> Vec<MetricRow> {
    let mut rows = Vec::new();

    for (key, value) in metrics.iter() {
        let Value::Array(list) = value else {
            rows.push(MetricRow {
                label: headline(&key.to_text()),
                value: format_scalar(value),
                indent: false,
            });
            continue;
        };

        let mut printed = 0usize;
        for (row_key, row) in list.iter() {
            if printed >= MAX_LIST_ROWS {
                rows.push(MetricRow {
                    label: format!(
                        "… {} more in the report",
                        list.len().saturating_sub(printed)
                    ),
                    value: String::new(),
                    indent: true,
                });
                break;
            }

            let Value::Array(fields) = row else {
                continue;
            };

            let label_value = [&Key::Str("path".to_owned()), &Key::Str("file".to_owned())]
                .into_iter()
                .find_map(|name| {
                    fields
                        .get(name)
                        .filter(|value| !matches!(value, Value::Null))
                });
            let label = match label_value {
                Some(Value::Str(label)) => label.clone(),
                _ => row_key.to_text(),
            };

            let detail: Vec<String> = fields
                .iter()
                .filter(|(field, field_value)| {
                    !matches!(field, Key::Str(name) if name == "path" || name == "file")
                        && !matches!(field_value, Value::Array(_))
                })
                .map(|(field, field_value)| {
                    format!(
                        "{} {}",
                        headline(&field.to_text()),
                        format_scalar(field_value)
                    )
                })
                .collect();

            rows.push(MetricRow {
                label,
                value: detail.join(" · "),
                indent: true,
            });
            printed += 1;
        }
    }

    rows
}

fn format_scalar(value: &Value) -> String {
    match value {
        Value::Null => "Unavailable".to_owned(),
        Value::Bool(true) => "yes".to_owned(),
        Value::Bool(false) => "no".to_owned(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Str(text) => text.clone(),
        Value::Array(_) => String::new(),
    }
}
