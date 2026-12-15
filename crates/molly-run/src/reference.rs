//! A part of the repository that a task names, so that the model looks at it.

use std::fmt;

use serde::Deserialize;

/// A file of the repository, or some of its lines.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub path: String,
    /// `None` stands for the whole file.
    pub lines: Option<Lines>,
}

impl Reference {
    /// The text of these lines with their line breaks, or the whole text.
    ///
    /// # Errors
    ///
    /// Returns the reason when the file has fewer lines.
    pub fn excerpt(&self, text: String) -> Result<String, String> {
        let Some(lines) = &self.lines else {
            return Ok(text);
        };
        let count = text.split_inclusive('\n').count();
        if lines.last > count {
            let reason = if count == 1 {
                "the file has 1 line".to_owned()
            } else {
                format!("the file has {count} lines")
            };
            return Err(reason);
        }
        Ok(text
            .split_inclusive('\n')
            .skip(lines.first - 1)
            .take(lines.last - lines.first + 1)
            .collect())
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path)?;
        if let Some(lines) = &self.lines {
            write!(f, ":{lines}")?;
        }
        Ok(())
    }
}

/// The first and the last line, counted from 1. It is only made from a text like `10-42`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Lines {
    first: usize,
    last: usize,
}

impl TryFrom<String> for Lines {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let invalid = || {
            format!(
                "the lines of a reference are written like \"10-42\", from the first to the last one and counted from 1, and not like \"{text}\""
            )
        };
        let Some((first, last)) = text.split_once('-') else {
            return Err(invalid());
        };
        let Ok(first) = first.parse::<usize>() else {
            return Err(invalid());
        };
        let Ok(last) = last.parse::<usize>() else {
            return Err(invalid());
        };
        if first < 1 || first > last {
            return Err(invalid());
        }
        let lines = Self { first, last };
        if lines.to_string() != text {
            return Err(invalid());
        }
        Ok(lines)
    }
}

impl fmt::Display for Lines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.first, self.last)
    }
}

#[cfg(test)]
mod tests;
