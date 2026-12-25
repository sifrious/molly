//! The repository a task belongs to, ported from `src/Contracts/RepositoryIdentity.php`.

use serde_json::{Value, json};

use crate::json_scalars::{optional_string, string};

/// A repository: `github` or `git`, an owner, a name and an optional URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryIdentity {
    pub provider: String,
    pub owner: String,
    pub name: String,
    pub url: Option<String>,
}

impl RepositoryIdentity {
    /// The PHP constructor.
    ///
    /// # Errors
    ///
    /// `CONTRACT_FIELD_INVALID` when the provider is not `github` or `git`, or the owner or the
    /// name is empty.
    pub fn new(provider: &str, owner: &str, name: &str, url: Option<&str>) -> Result<Self, String> {
        if !matches!(provider, "github" | "git") {
            return Err(
                "CONTRACT_FIELD_INVALID: repository.provider must be github or git.".to_owned(),
            );
        }
        if owner.is_empty() || name.is_empty() {
            return Err(
                "CONTRACT_FIELD_INVALID: repository.owner and repository.name are required."
                    .to_owned(),
            );
        }

        Ok(Self {
            provider: provider.to_owned(),
            owner: owner.to_owned(),
            name: name.to_owned(),
            url: url.map(str::to_owned),
        })
    }

    /// `RepositoryIdentity::fromArray`: `provider`, `owner`, `name` and an optional `url`.
    ///
    /// # Errors
    ///
    /// The field errors of `JsonDocument`, then those of [`RepositoryIdentity::new`].
    pub fn from_value(data: &Value) -> Result<Self, String> {
        let provider = string(data, "provider")?;
        let owner = string(data, "owner")?;
        let name = string(data, "name")?;
        let url = optional_string(data, "url")?;

        Self::new(&provider, &owner, &name, url.as_deref())
    }

    /// `RepositoryIdentity::toArray`: the URL is `null` when there is none.
    pub fn to_value(&self) -> Value {
        json!({
            "provider": self.provider,
            "owner": self.owner,
            "name": self.name,
            "url": self.url,
        })
    }
}
