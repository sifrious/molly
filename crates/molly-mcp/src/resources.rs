//! The two resource templates, ported from `SeamPackResource` and `SeamRunResource`.

use molly_seams::SeamError;
use molly_seams::packs;
use serde_json::{Value, json};

use crate::php_json::{Slashes, encode, php_assoc};
use crate::seam_error::answered;
use crate::seam_runs;
use crate::server::MollyConfig;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resource {
    /// `molly://seams/{package}/{seam}`
    SeamPack {
        uri: String,
        package: String,
        seam: String,
    },
    /// `molly://seam-runs/{revision}`
    SeamRun { uri: String, revision: String },
}

/// `UriTemplate::match`: each `{variable}` is one or more characters other than `/`.
fn variable(text: &str) -> Option<&str> {
    (!text.is_empty() && !text.contains('/')).then_some(text)
}

/// Finds the resource whose template matches `uri`, as `ResolvesResources::resolveResource` does.
pub fn resolve(uri: &str) -> Option<Resource> {
    if let Some(rest) = uri.strip_prefix("molly://seams/")
        && let Some((package, seam)) = rest.split_once('/')
        && let (Some(package), Some(seam)) = (variable(package), variable(seam))
    {
        return Some(Resource::SeamPack {
            uri: uri.to_owned(),
            package: package.to_owned(),
            seam: seam.to_owned(),
        });
    }
    if let Some(revision) = uri.strip_prefix("molly://seam-runs/").and_then(variable) {
        return Some(Resource::SeamRun {
            uri: uri.to_owned(),
            revision: revision.to_owned(),
        });
    }
    None
}

fn failure_message(failure: SeamError) -> String {
    answered(failure).full_message()
}

/// The `contents` entry of a `resources/read` result, or the exception message PHP would raise.
pub fn read(config: &MollyConfig, resource: &Resource) -> Result<Value, String> {
    let (uri, data) = match resource {
        Resource::SeamPack { uri, package, seam } => (
            uri,
            packs::inspect(
                &config.package_root,
                &config.workspace.to_string_lossy(),
                &format!("{package}/{seam}"),
                true,
            )
            .map_err(failure_message)?,
        ),
        Resource::SeamRun { uri, revision } => (
            uri,
            seam_runs::inspect(config, revision).map_err(failure_message)?,
        ),
    };
    Ok(json!({
        "text": encode(&php_assoc(&data), Slashes::Plain),
        "uri": uri,
        "mimeType": "application/json",
    }))
}
