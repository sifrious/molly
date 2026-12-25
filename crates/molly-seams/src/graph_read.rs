//! `ProjectSeamGraph::handle`: the catalogue, the packs and the lock. A saved revision needs the
//! application database, so a caller that has one hands it to [`graph_with`].

use std::path::Path;

use serde_json::Value;

use crate::SeamError;
use crate::graph_project::{Input, PackRow, RevisionInput, closed, project};
use crate::graph_steps;
use crate::graph_template;
use crate::graph_workspace::read_lock;
use crate::packs::{self, bundled_path, json_object, read_file, real_directory};

/// `array_keys(PreviewSeamTests::ADAPTERS)`.
const ADAPTERS: [&str; 2] = ["http", "console"];
/// `package_root('molly-seams.path')`.
const OVERRIDES: &str = "resources/molly/seams";
const BUNDLED: &str = "resources/seams/packs";

/// `ProjectSeamGraph::handle` without a revision: the catalogue, every pack and the lock, projected.
///
/// # Errors
///
/// A [`SeamError`] when the workspace, catalogue or a pack check cannot be read or evaluated.
pub fn graph(package_root: &Path, workspace: &str) -> Result<Value, SeamError> {
    graph_with(package_root, workspace, |_, _| Ok(None))
}

/// `ProjectSeamGraph::handle` with the saved revision that `revision` reads, for a caller that has
/// the application database. It gets the workspace as text and as a real path, and runs last, so an
/// error in the lock, the catalogue or a pack is the one reported.
///
/// # Errors
///
/// As [`graph`], or the error of `revision`.
pub fn graph_with(
    package_root: &Path,
    workspace: &str,
    revision: impl FnOnce(&str, &Path) -> Result<Option<RevisionInput>, SeamError>,
) -> Result<Value, SeamError> {
    let root = real_directory(Path::new(workspace))?;
    let workspace = root.to_string_lossy().into_owned();
    let lock = read_lock(&root)?;
    let catalogue = packs::catalogue(package_root)?;
    let packs = pack_rows(package_root, &workspace)?;
    let revision = revision(&workspace, &root)?;
    project(&Input {
        catalogue: &catalogue,
        packs: &packs,
        adapters: &ADAPTERS,
        lock: &lock,
        revision: revision.as_ref(),
    })
}

/// A seam failure that PHP would raise as an exception the tool reports as it is.
fn unavailable_inside(failure: &SeamError) -> Option<SeamError> {
    (failure.code == "SEAM_OPERATION_UNAVAILABLE").then(|| {
        closed(&format!(
            "a pack check stopped: {}",
            failure.message.trim_end_matches('.')
        ))
    })
}

/// The catalogue guide of a bundled pack, so a broken override still maps to its seam.
fn bundled_guide(package_root: &Path, id: &str) -> Option<String> {
    let bytes = read_file(
        &bundled_path(package_root),
        &format!("{id}/manifest.json"),
        "INSTRUCTION_PACK_INVALID",
    )
    .ok()?;
    let manifest = json_object(&bytes, "manifest.json").ok()?;
    manifest
        .get("source_guide_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn error_row(id: &str, guide: Option<String>, error: Value) -> PackRow {
    PackRow {
        id: id.to_owned(),
        guide,
        source: None,
        digest: None,
        manifest: None,
        steps: Vec::new(),
        local_changes: serde_json::json!([]),
        location: None,
        error: Some(error),
    }
}

/// A pack counts only when `molly:seam plan` would accept it: it loads, its package is supported,
/// its steps validate and its template passes the preview rules. Adapter registration is checked by the projection.
fn pack_rows(package_root: &Path, workspace: &str) -> Result<Vec<PackRow>, SeamError> {
    let listed = packs::list(package_root, workspace)?;
    let mut rows = Vec::new();
    for row in listed.as_array().cloned().unwrap_or_default() {
        let id = row
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| closed("a listed pack has no id."))?
            .to_owned();
        if let Some(error) = row.get("error").filter(|error| !error.is_null()) {
            if error.get("code").and_then(Value::as_str) == Some("SEAM_OPERATION_UNAVAILABLE") {
                return Err(closed(&format!(
                    "a pack check stopped: {}",
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                )));
            }
            rows.push(error_row(
                &id,
                bundled_guide(package_root, &id),
                error.clone(),
            ));
            continue;
        }
        let checked =
            packs::inspect_pack(package_root, workspace, &id, true).and_then(|inspected| {
                let steps = inspected
                    .pack
                    .plan
                    .get("steps")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or_else(|| closed("a pack plan has no list of steps."))?;
                graph_steps::validate(&steps)?;
                graph_template::template(&inspected.pack)?;
                Ok((inspected, steps))
            });
        match checked {
            Ok((inspected, steps)) => {
                let application = inspected.application;
                rows.push(PackRow {
                    id: id.clone(),
                    guide: None,
                    source: Some(
                        if application {
                            "application"
                        } else {
                            "package"
                        }
                        .to_owned(),
                    ),
                    digest: Some(inspected.pack.digest.clone()),
                    manifest: Some(inspected.pack.manifest.clone()),
                    steps,
                    local_changes: serde_json::json!(inspected.local_changes),
                    location: Some(format!(
                        "{}/{id}",
                        if application { OVERRIDES } else { BUNDLED }
                    )),
                    error: None,
                });
            }
            Err(failure) => {
                if let Some(stopped) = unavailable_inside(&failure) {
                    return Err(stopped);
                }
                // The pack loaded, so its own manifest names its seam even when it cannot run.
                let guide = row
                    .get("manifest")
                    .and_then(|manifest| manifest.get("source_guide_id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                rows.push(error_row(&id, guide, failure.to_value()));
            }
        }
    }

    Ok(rows)
}
