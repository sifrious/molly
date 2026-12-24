//! `SecretRedactor` as the journal uses it: the secrets of this process plus the `.env` file of
//! the workspace named by the caller, read the way the PHP class reads it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use molly_redaction::{DotenvError, EnvPair, Redactor, WorkspaceEnv, read_workspace_env};
use molly_settings::CodedError;
use serde_json::Value;

/// A cache of one redactor per workspace.
pub struct Redaction {
    environment: Vec<EnvPair>,
    redactors: RefCell<HashMap<String, Rc<Redactor>>>,
}

impl Redaction {
    /// Reads the environment of this process once.
    pub fn new() -> Self {
        let environment = std::env::vars_os()
            .flat_map(|(name, value)| {
                let name = name.to_string_lossy().into_owned();
                let lossy = value.to_string_lossy().into_owned().into_bytes();
                [(name.clone(), lossy), (name, value.into_encoded_bytes())]
            })
            .collect();

        Self {
            environment,
            redactors: RefCell::new(HashMap::new()),
        }
    }

    /// The redactor for `workspace`, whose `.env` adds its secrets.
    ///
    /// # Errors
    ///
    /// `REDACTION_UNSUPPORTED` when the `.env` uses a form this port does not resolve. The
    /// command writes nothing, because a guess could leave a secret in its output.
    fn redactor(&self, workspace: Option<&str>) -> Result<Rc<Redactor>, CodedError> {
        let key = workspace.unwrap_or_default().to_owned();
        if let Some(known) = self.redactors.borrow().get(&key) {
            return Ok(Rc::clone(known));
        }

        let from_file = match read_workspace_env(workspace.map(Path::new)) {
            Ok(file) => file,
            Err(DotenvError::Invalid) => WorkspaceEnv::Invalid,
            Err(DotenvError::Unsupported(form)) => {
                return Err(CodedError::new(format!(
                    "REDACTION_UNSUPPORTED: The workspace .env uses {form}, which molly-core does not resolve, so Molly wrote nothing."
                )));
            }
        };
        let redactor = Rc::new(Redactor::new(&self.environment, &from_file));
        self.redactors
            .borrow_mut()
            .insert(key, Rc::clone(&redactor));

        Ok(redactor)
    }

    /// `SecretRedactor::text($text, $workspace)` on bytes.
    pub fn text(&self, text: &[u8], workspace: Option<&str>) -> Result<Vec<u8>, CodedError> {
        Ok(self.redactor(workspace)?.text(text))
    }

    /// `SecretRedactor::value($value, $workspace)`.
    pub fn value(&self, value: &Value, workspace: Option<&str>) -> Result<Value, CodedError> {
        Ok(self.redactor(workspace)?.value(value))
    }
}
