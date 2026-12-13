//! The XML that PHPUnit and Pest write, as far as the verifier needs it. Everything that these
//! two programs do not write is an error.

/// One element of a document.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    /// The element that it is in, as an index into the list of all elements.
    pub parent: Option<usize>,
}

impl Element {
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The elements of a document in their order, or why it cannot be read. `known` are the names
/// that an element can have.
pub(crate) fn elements(_document: &[u8], _known: &[&str]) -> Result<Vec<Element>, String> {
    Err("the reader is not written yet".to_owned())
}

#[cfg(test)]
mod tests;
