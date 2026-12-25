//! One protected acceptance test, ported from `src/Contracts/AcceptanceTest.php`.

use serde_json::{Value, json};

use crate::json_ids::{assert_uuid, is_hex_groups, relative_path, uuid};
use crate::json_scalars::string;

/// A protected test: its ID, its path in the workspace and the SHA-256 of its contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptanceTest {
    pub id: String,
    pub path: String,
    pub digest: String,
}

impl AcceptanceTest {
    /// The PHP constructor. The ID is checked but kept as given, as PHP keeps it.
    ///
    /// # Errors
    ///
    /// `CONTRACT_FIELD_INVALID` when the ID is not a UUID, the path is not a relative path to a
    /// PHP file under `tests/`, or the digest is not 64 lowercase hex digits.
    pub fn new(id: &str, path: &str, digest: &str) -> Result<Self, String> {
        assert_uuid(id, "acceptance_tests.id")?;
        relative_path(path, "acceptance_tests.path")?;
        if !path.starts_with("tests/") || !path.ends_with(".php") {
            return Err(
                "CONTRACT_FIELD_INVALID: acceptance_tests.path must be a PHP file under tests/."
                    .to_owned(),
            );
        }
        if !is_hex_groups(digest, &[64], true) {
            return Err(
                "CONTRACT_FIELD_INVALID: acceptance_tests.digest must be a SHA-256 hex digest."
                    .to_owned(),
            );
        }

        Ok(Self {
            id: id.to_owned(),
            path: path.to_owned(),
            digest: digest.to_owned(),
        })
    }

    /// `AcceptanceTest::fromArray`: `id` (lowercased), `path` and `digest`.
    ///
    /// # Errors
    ///
    /// The field errors of `JsonDocument`, then those of [`AcceptanceTest::new`].
    pub fn from_value(data: &Value) -> Result<Self, String> {
        let id = uuid(data, "id")?;
        let path = string(data, "path")?;
        let digest = string(data, "digest")?;

        Self::new(&id, &path, &digest)
    }

    /// `AcceptanceTest::toArray`.
    pub fn to_value(&self) -> Value {
        json!({"id": self.id, "path": self.path, "digest": self.digest})
    }
}
