//! Port of `src/Complexity/Support/CleverConfig.php` and `config/molly-complexity.php`.
//!
//! PHP reads `config('molly-complexity.*')` and narrows each value to a real type, falling back to
//! the shipped default when a value has the wrong type. Rust has no config repository: the caller
//! builds a [`CleverConfig`] from [`CleverConfig::new`] (the shipped defaults for one root) and
//! sets the fields it wants to change. Whether Clever may run at all stays the host's decision.

/// The settings of one Clever run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleverConfig {
    /// `molly-complexity.root`: the directory every probe measures.
    pub root: String,
    /// `molly-complexity.report.path`.
    pub report_path: String,
    /// `molly-complexity.owned_diff.paths`.
    pub owned_paths: Vec<String>,
    /// `molly-complexity.owned_diff.extensions`.
    pub owned_extensions: Vec<String>,
    /// `molly-complexity.welds.paths`.
    pub weld_paths: Vec<String>,
    /// `molly-complexity.welds.facades`.
    pub extra_facades: Vec<String>,
    /// `molly-complexity.welds.max_sites`.
    pub max_sites: usize,
    /// `molly-complexity.lonely.min_lines`.
    pub lonely_min_lines: u64,
    /// `molly-complexity.lonely.limit`.
    pub lonely_limit: usize,
    /// `molly-complexity.churn.since`; `None` measures the whole history.
    pub churn_since: Option<String>,
    /// `molly-complexity.churn.limit`.
    pub churn_limit: usize,
    /// `molly-complexity.exclude`: directory names skipped at any depth.
    pub exclude_dirs: Vec<String>,
    /// `app.name`, written to the report as `app_name`.
    pub app_name: String,
    /// `app()->environment()`, written to the report as `environment`.
    pub environment: String,
    /// The Composer version of `sifrious/molly`, written to the report as `package_version`.
    pub package_version: String,
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

impl CleverConfig {
    /// The shipped defaults of `config/molly-complexity.php` for one root. The report goes to
    /// `<root>/storage/molly/complexity/report.json`, where Laravel's `storage_path()` points.
    #[must_use]
    pub fn new(root: &str) -> Self {
        let base = root.trim_end_matches('/');

        CleverConfig {
            root: root.to_owned(),
            report_path: format!("{base}/storage/molly/complexity/report.json"),
            owned_paths: strings(&[
                "app",
                "bootstrap",
                "config",
                "database",
                "routes",
                "resources/js",
            ]),
            owned_extensions: strings(&["php", "js", "ts", "jsx", "tsx", "vue", "css", "json"]),
            weld_paths: strings(&["app"]),
            extra_facades: Vec::new(),
            max_sites: 200,
            lonely_min_lines: 30,
            lonely_limit: 10,
            churn_since: Some("24 months ago".to_owned()),
            churn_limit: 20,
            exclude_dirs: Vec::new(),
            app_name: "Laravel".to_owned(),
            environment: "local".to_owned(),
            package_version: "unknown".to_owned(),
        }
    }
}
