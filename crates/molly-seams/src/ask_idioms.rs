//! The native Laravel mechanism behind each registered seam adapter and each construction Ask can
//! point at, and the evidence that cites it.
//!
//! An idiom is Molly's own statement, keyed by adapter (`http`, `console`, the adapters
//! [`crate::graph_read`] registers) or by construction. It is never read from an editable pack.
//! It counts as cited only when the compiled evidence pack holds an available framework
//! documentation item for the installed version that names one of its symbols or documentation
//! keys. The bundled planning guide sources (`molly_guide`) are listed as background, with their
//! digest checked and their Laravel major compared to the installed one.

use std::path::Path;

use molly_knowledge::evidence::EvidencePack;
use molly_knowledge::laravel_version::major_from_version;
use molly_knowledge::namespaces::{GraphNamespace, SourceStatus, VersionCompatibility};
use serde_json::{Value, json};

use crate::ask::{citation, inert_text};
use crate::packs::sha256_hex;

/// A native Laravel mechanism Molly can recommend.
pub(crate) struct Idiom {
    pub id: &'static str,
    pub primitive: &'static str,
    pub verification: &'static str,
    /// Framework symbols an evidence item must name to cite this idiom.
    pub symbols: &'static [&'static str],
    /// Framework documentation keys that cite this idiom.
    pub doc_keys: &'static [&'static str],
    /// `resources/planning/guide.json` source IDs.
    pub guide_sources: &'static [&'static str],
}

/// The `http` adapter: stateless JSON controllers reached through a registered route.
pub(crate) const HTTP: Idiom = Idiom {
    id: "laravel.http.registered-route",
    primitive: "Register the route with the router (Route::get in routes/web.php or routes/api.php) and point it at a controller action that returns response()->json(...). Resolve collaborators through constructor or method injection instead of building them in the controller.",
    verification: "Call the registered route with Laravel's HTTP test client and assert the exact status and JSON body. Calling the controller method directly skips routing and middleware.",
    symbols: &[
        "Illuminate\\Routing\\Router",
        "Illuminate\\Support\\Facades\\Route",
        "Illuminate\\Http\\JsonResponse",
        "Illuminate\\Foundation\\Testing\\Concerns\\MakesHttpRequests",
    ],
    doc_keys: &["routing", "controllers", "responses", "http-tests"],
    guide_sources: &["laravel-routing", "laravel-testing", "laravel-container"],
};

/// The `console` adapter: non-interactive Artisan commands run by name.
pub(crate) const CONSOLE: Idiom = Idiom {
    id: "laravel.console.registered-command",
    primitive: "Declare the command's signature on an Illuminate\\Console\\Command subclass, write output with $this->info() or $this->line(), and return the exit code from handle(). Let handle() receive the application action through method injection.",
    verification: "Run the registered command by name with $this->artisan(...)->expectsOutput(...)->assertExitCode(...). Calling handle() directly skips registration and argument parsing.",
    symbols: &[
        "Illuminate\\Console\\Command",
        "Illuminate\\Foundation\\Testing\\Concerns\\InteractsWithConsole",
    ],
    doc_keys: &["artisan", "console-tests"],
    guide_sources: &["laravel-testing", "laravel-container"],
};

/// Construction through the service container instead of `new`, factories or locators.
pub(crate) const CONTAINER: Idiom = Idiom {
    id: "laravel.container.injection",
    primitive: "Type-hint the concrete class in the constructor or method and let the service container build it. A class with no interface binding needs no configuration; bind in a service provider only when the implementation must vary.",
    verification: "",
    symbols: &[
        "Illuminate\\Container\\Container",
        "Illuminate\\Contracts\\Container\\Container",
        "Illuminate\\Foundation\\Application",
    ],
    doc_keys: &["container"],
    guide_sources: &["laravel-container", "mary-tarpit"],
};

/// The idiom for a registered adapter.
pub(crate) fn for_adapter(adapter: &str) -> Option<&'static Idiom> {
    match adapter {
        "http" => Some(&HTTP),
        "console" => Some(&CONSOLE),
        _ => None,
    }
}

/// The planning guide sources, read once per guidance build.
pub(crate) struct Guide {
    sources: Vec<Value>,
}

impl Guide {
    /// Reads `resources/planning/guide.json` and checks each listed source file against its
    /// recorded SHA-256. An unreadable guide lists no sources; it never blocks the answer.
    pub(crate) fn read(package_root: &Path, installed_major: Option<&str>) -> Self {
        let root = package_root.join("resources/planning");
        let graph: Value = std::fs::read_to_string(root.join("guide.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null);
        let sources = graph["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|source| {
                let path = source["path"].as_str().unwrap_or_default();
                let recorded = source["sha256"].as_str().unwrap_or_default();
                let safe =
                    path.starts_with("sources/") && path.ends_with(".md") && !path.contains("..");
                let verified = safe
                    && std::fs::read(root.join(path))
                        .is_ok_and(|bytes| sha256_hex(&bytes) == recorded);
                let title = source["title"].as_str().unwrap_or_default();
                let laravel_major = title.strip_prefix("Laravel ").and_then(major_from_version);
                let matches = laravel_major
                    .as_deref()
                    .map(|major| Some(major) == installed_major);
                json!({
                    "id": inert_text(source["id"].as_str().unwrap_or_default()),
                    "title": inert_text(title),
                    "url": inert_text(source["url"].as_str().unwrap_or_default()),
                    "revision": inert_text(source["revision"].as_str().unwrap_or_default()),
                    "path": format!("resources/planning/{}", inert_text(path)),
                    "sha256": inert_text(recorded),
                    "digest_verified": verified,
                    "laravel_major": laravel_major,
                    "matches_installed_major": matches,
                })
            })
            .collect();
        Self { sources }
    }

    /// The guide source records with these IDs, in the order given.
    pub(crate) fn lookup(&self, ids: &[&str]) -> Vec<Value> {
        ids.iter()
            .filter_map(|id| {
                self.sources
                    .iter()
                    .find(|source| source["id"] == *id)
                    .cloned()
            })
            .collect()
    }
}

fn doc_key(item_id: &str) -> &str {
    item_id.rsplit(':').next().unwrap_or_default()
}

impl Idiom {
    /// The idiom with its framework citations from the compiled pack and its guide sources.
    pub(crate) fn cite(&self, pack: &EvidencePack, guide: &Guide) -> Value {
        let framework = &pack.sources.framework;
        let usable = framework.status == SourceStatus::Available
            && framework.compatibility == VersionCompatibility::Supported;
        let mut citations = Vec::new();
        if usable {
            for item in pack
                .items
                .iter()
                .filter(|item| item.namespace == GraphNamespace::Framework)
            {
                let symbol = self
                    .symbols
                    .iter()
                    .find(|symbol| item.content.contains(*symbol));
                let key = self.doc_keys.iter().find(|key| doc_key(&item.id) == **key);
                let matched = match (symbol, key) {
                    (Some(symbol), _) => format!("symbol {symbol}"),
                    (None, Some(key)) => format!("documentation key {key}"),
                    (None, None) => continue,
                };
                let mut cited = citation(item);
                if let Some(map) = cited.as_object_mut() {
                    map.insert("matched".to_owned(), json!(matched));
                }
                citations.push(cited);
            }
        }
        let mut missing = Vec::new();
        if !usable {
            missing.push(format!(
                "Framework documentation is {} ({}) for the installed version, so no version-specific span can cite this idiom.",
                framework.status.as_str(),
                framework.compatibility.as_str()
            ));
        } else if citations.is_empty() {
            missing.push(format!(
                "No framework documentation item in the compiled evidence pack names {} or the documentation keys {}. Ask again with explicit_references for them.",
                self.symbols.join(", "),
                self.doc_keys.join(", ")
            ));
        }
        json!({
            "id": self.id,
            "basis": "advisory",
            "status": if citations.is_empty() { "uncited" } else { "cited" },
            "primitive": self.primitive,
            "verification": if self.verification.is_empty() { Value::Null } else { json!(self.verification) },
            "symbols": self.symbols,
            "framework_source": {
                "status": framework.status,
                "compatibility": framework.compatibility,
                "package_version": framework.package_version,
                "docs_revision": framework.docs_revision,
            },
            "framework_citations": citations,
            "guide_sources": guide.lookup(self.guide_sources),
            "missing_evidence": missing,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adapters_map_to_their_idioms_only() {
        assert_eq!(for_adapter("http").map(|idiom| idiom.id), Some(HTTP.id));
        assert_eq!(
            for_adapter("console").map(|idiom| idiom.id),
            Some(CONSOLE.id)
        );
        assert!(for_adapter("queue").is_none());
        assert_eq!(
            doc_key("framework:laravel/framework@12.4.1:container"),
            "container"
        );
    }

    #[test]
    fn the_bundled_guide_sources_verify_and_compare_majors() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let guide = Guide::read(&root, Some("12"));
        let container = guide.lookup(&["laravel-container"]);
        assert_eq!(container.len(), 1);
        assert_eq!(container[0]["digest_verified"], true);
        assert_eq!(container[0]["laravel_major"], "13");
        assert_eq!(container[0]["matches_installed_major"], false);
        let tarpit = guide.lookup(&["mary-tarpit"]);
        assert_eq!(tarpit[0]["matches_installed_major"], Value::Null);
        assert!(
            Guide::read(Path::new("/nonexistent-molly"), None)
                .sources
                .is_empty()
        );
    }
}
