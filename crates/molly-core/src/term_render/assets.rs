//! Scene assets bound to SHA-256 digests (principle G).
//!
//! The glyph sets, the ANSI theme, the scene templates and the code trace script are JSON files
//! compiled into the binary. `assets/manifest.json` names each file with its kind, size and
//! SHA-256. Loading checks every file against the manifest before parsing it, and refuses a file
//! whose digest differs or that the manifest does not list.
//!
//! [`AssetStore`] keeps the parsed assets in memory. With `cache_off` it loads and checks them
//! again for every frame instead; the frames it renders are the same bytes either way.

use std::cell::{Cell, OnceCell};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::buffer::Style;
use super::events::{CheckOutcome, RunState};
use super::unicode;

const MANIFEST: &[u8] = include_bytes!("assets/manifest.json");
const FILES: [(&str, &[u8]); 4] = [
    ("glyphs.json", include_bytes!("assets/glyphs.json")),
    ("theme.json", include_bytes!("assets/theme.json")),
    ("scenes.json", include_bytes!("assets/scenes.json")),
    ("code-trace.json", include_bytes!("assets/code-trace.json")),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetError {
    Manifest(String),
    Missing(String),
    Unlisted(String),
    DigestMismatch {
        name: String,
        expected: String,
        actual: String,
    },
    Invalid {
        name: String,
        message: String,
    },
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssetError::Manifest(message) => write!(f, "asset manifest: {message}"),
            AssetError::Missing(name) => write!(f, "asset {name} is in the manifest but missing"),
            AssetError::Unlisted(name) => write!(f, "asset {name} is not in the manifest"),
            AssetError::DigestMismatch {
                name,
                expected,
                actual,
            } => write!(
                f,
                "asset {name} digest mismatch: the manifest has sha256:{expected}, the file is sha256:{actual}"
            ),
            AssetError::Invalid { name, message } => write!(f, "asset {name}: {message}"),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetManifest {
    format: String,
    assets: Vec<AssetEntry>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetEntry {
    name: String,
    kind: String,
    bytes: u64,
    sha256: String,
}

/// The raw bytes of the manifest and of each asset file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetBundle {
    manifest: Vec<u8>,
    files: Vec<(String, Vec<u8>)>,
}

impl AssetBundle {
    pub fn builtin() -> AssetBundle {
        AssetBundle {
            manifest: MANIFEST.to_vec(),
            files: FILES
                .iter()
                .map(|(name, bytes)| ((*name).to_owned(), bytes.to_vec()))
                .collect(),
        }
    }

    /// The bundle with one file's bytes replaced, as a tampered or edited copy would be.
    #[cfg(test)]
    pub fn with_file(mut self, name: &str, bytes: &[u8]) -> AssetBundle {
        match self.files.iter_mut().find(|(n, _)| n == name) {
            Some((_, existing)) => *existing = bytes.to_vec(),
            None => self.files.push((name.to_owned(), bytes.to_vec())),
        }
        self
    }

    fn file(&self, name: &str) -> Option<&[u8]> {
        self.files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, bytes)| bytes.as_slice())
    }

    pub fn manifest_digest(&self) -> String {
        format!("sha256:{:x}", Sha256::digest(&self.manifest))
    }

    /// Bytes of every asset file, without the manifest.
    pub fn total_bytes(&self) -> usize {
        self.files.iter().map(|(_, bytes)| bytes.len()).sum()
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateGlyphs {
    pub queued: String,
    pub running: String,
    pub blocked: String,
    pub recovering: String,
    pub passed: String,
    pub failed: String,
    pub paused: String,
    pub cancelled: String,
    pub unreported: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckGlyphs {
    pub pending: String,
    pub passed: String,
    pub failed: String,
    pub skipped: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlyphSet {
    pub spinner: Vec<String>,
    pub pulse: Vec<String>,
    pub idle: String,
    pub states: StateGlyphs,
    pub checks: CheckGlyphs,
    pub focus: String,
    pub edge: String,
    pub blocker: String,
    pub recovery: String,
    pub rule: String,
    pub vbar: String,
    pub bar_full: String,
    pub bar_empty: String,
    pub cursor: String,
    pub ellipsis: String,
}

impl GlyphSet {
    pub fn state(&self, state: Option<RunState>) -> &str {
        let s = &self.states;
        match state {
            None => &s.unreported,
            Some(RunState::Queued) => &s.queued,
            Some(RunState::Running) => &s.running,
            Some(RunState::Blocked) => &s.blocked,
            Some(RunState::Recovering) => &s.recovering,
            Some(RunState::Passed) => &s.passed,
            Some(RunState::Failed) => &s.failed,
            Some(RunState::Paused) => &s.paused,
            Some(RunState::Cancelled) => &s.cancelled,
        }
    }

    pub fn check(&self, outcome: CheckOutcome) -> &str {
        match outcome {
            CheckOutcome::Pending => &self.checks.pending,
            CheckOutcome::Passed => &self.checks.passed,
            CheckOutcome::Failed => &self.checks.failed,
            CheckOutcome::Skipped => &self.checks.skipped,
        }
    }

    fn every(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.spinner.iter().map(String::as_str).collect();
        all.extend(self.pulse.iter().map(String::as_str));
        all.push(&self.idle);
        all.push(self.state(None));
        all.extend(RunState::ALL.into_iter().map(|s| self.state(Some(s))));
        all.extend(
            [
                CheckOutcome::Pending,
                CheckOutcome::Passed,
                CheckOutcome::Failed,
                CheckOutcome::Skipped,
            ]
            .into_iter()
            .map(|o| self.check(o)),
        );
        all.extend([
            self.focus.as_str(),
            &self.edge,
            &self.blocker,
            &self.recovery,
            &self.rule,
            &self.vbar,
            &self.bar_full,
            &self.bar_empty,
            &self.cursor,
            &self.ellipsis,
        ]);

        all
    }

    /// Every glyph takes exactly one column, so layouts never depend on the glyph set.
    fn validate(&self, set: &str, ascii: bool) -> Result<(), String> {
        if self.spinner.is_empty() || self.pulse.is_empty() {
            return Err(format!("{set}: spinner and pulse need at least one frame"));
        }
        for glyph in self.every() {
            if unicode::display_width(glyph) != 1 || unicode::clusters(glyph).len() != 1 {
                return Err(format!("{set}: glyph {glyph:?} is not one column wide"));
            }
            if ascii && !glyph.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(format!("{set}: glyph {glyph:?} is not printable ASCII"));
            }
        }

        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlyphSets {
    format: String,
    pub unicode: GlyphSet,
    pub ascii: GlyphSet,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    format: String,
    styles: BTreeMap<String, String>,
}

/// SGR parameters for each style. A style with no parameters is drawn in the default color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    sgr: BTreeMap<Style, String>,
}

impl Theme {
    pub fn sgr(&self, style: Style) -> Option<&str> {
        self.sgr
            .get(&style)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    /// The theme as style names and SGR parameters, for external adapters.
    pub fn to_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (style, sgr) in &self.sgr {
            map.insert(style.name().to_owned(), serde_json::json!(sgr));
        }

        serde_json::Value::Object(map)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DagTemplate {
    pub title: String,
    pub details: String,
    pub blocked: String,
    pub two_column_min_cols: u16,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceTemplate {
    pub title: String,
    pub note: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusTemplate {
    pub title: String,
    pub sessions: String,
    pub workers: String,
    pub blocked: String,
    pub recovery: String,
    pub log: String,
    pub two_column_min_cols: u16,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub spinner_ms: u64,
    pub pulse_ms: u64,
    pub cursor_ms: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneTemplates {
    format: String,
    pub evidence_dag: DagTemplate,
    pub code_trace: TraceTemplate,
    pub molly_status: StatusTemplate,
    pub motion: Motion,
    pub keys: String,
}

/// A `typing-script.v1` script: each step types one line, one character every `char_ms`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypingScript {
    format: String,
    pub file: String,
    pub char_ms: u64,
    pub steps: Vec<TraceStep>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TraceStep {
    pub text: String,
    /// Character offsets `[start, end)` of the span this step highlights.
    #[serde(default)]
    pub span: Option<[usize; 2]>,
}

#[derive(Clone, Debug)]
pub struct LoadedAssets {
    pub glyphs: GlyphSets,
    pub theme: Theme,
    pub scenes: SceneTemplates,
    pub trace: TypingScript,
}

fn hex_digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn parse<T: serde::de::DeserializeOwned>(name: &str, bytes: &[u8]) -> Result<T, AssetError> {
    serde_json::from_slice(bytes).map_err(|error| AssetError::Invalid {
        name: name.to_owned(),
        message: error.to_string(),
    })
}

fn invalid(name: &str, message: String) -> AssetError {
    AssetError::Invalid {
        name: name.to_owned(),
        message,
    }
}

/// Check every file against the manifest, then parse and validate it.
pub fn load(bundle: &AssetBundle) -> Result<LoadedAssets, AssetError> {
    let manifest: AssetManifest = serde_json::from_slice(&bundle.manifest)
        .map_err(|error| AssetError::Manifest(error.to_string()))?;
    if manifest.format != "molly-term-assets/1" {
        return Err(AssetError::Manifest(format!(
            "unknown format {:?}",
            manifest.format
        )));
    }
    for (name, _) in &bundle.files {
        if !manifest.assets.iter().any(|entry| entry.name == *name) {
            return Err(AssetError::Unlisted(name.clone()));
        }
    }

    let verified = |kind: &str| -> Result<(String, &[u8]), AssetError> {
        let entry = manifest
            .assets
            .iter()
            .find(|entry| entry.kind == kind)
            .ok_or_else(|| AssetError::Manifest(format!("no {kind} asset")))?;
        let bytes = bundle
            .file(&entry.name)
            .ok_or_else(|| AssetError::Missing(entry.name.clone()))?;
        let actual = hex_digest(bytes);
        if actual != entry.sha256 {
            return Err(AssetError::DigestMismatch {
                name: entry.name.clone(),
                expected: entry.sha256.clone(),
                actual,
            });
        }
        if bytes.len() as u64 != entry.bytes {
            return Err(AssetError::Manifest(format!(
                "{} is {} bytes, the manifest says {}",
                entry.name,
                bytes.len(),
                entry.bytes
            )));
        }

        Ok((entry.name.clone(), bytes))
    };

    let (name, bytes) = verified("glyphs")?;
    let glyphs: GlyphSets = parse(&name, bytes)?;
    if glyphs.format != "molly-term-glyphs/1" {
        return Err(invalid(
            &name,
            format!("unknown format {:?}", glyphs.format),
        ));
    }
    glyphs
        .unicode
        .validate("unicode", false)
        .and_then(|()| glyphs.ascii.validate("ascii", true))
        .map_err(|message| invalid(&name, message))?;

    let (name, bytes) = verified("theme")?;
    let file: ThemeFile = parse(&name, bytes)?;
    if file.format != "molly-term-theme/1" {
        return Err(invalid(&name, format!("unknown format {:?}", file.format)));
    }
    let mut sgr = BTreeMap::new();
    for (key, value) in file.styles {
        let style = Style::from_name(&key)
            .ok_or_else(|| invalid(&name, format!("unknown style {key:?}")))?;
        if value.len() > 32 || !value.bytes().all(|b| b.is_ascii_digit() || b == b';') {
            return Err(invalid(
                &name,
                format!("style {key:?} needs SGR digits and semicolons, not {value:?}"),
            ));
        }
        sgr.insert(style, value);
    }
    let theme = Theme { sgr };

    let (name, bytes) = verified("scene-templates")?;
    let scenes: SceneTemplates = parse(&name, bytes)?;
    if scenes.format != "molly-term-scenes/1" {
        return Err(invalid(
            &name,
            format!("unknown format {:?}", scenes.format),
        ));
    }
    let motion = scenes.motion;
    if motion.spinner_ms == 0 || motion.pulse_ms == 0 || motion.cursor_ms == 0 {
        return Err(invalid(
            &name,
            "motion periods must be above 0 ms".to_owned(),
        ));
    }

    let (name, bytes) = verified("code-trace")?;
    let trace: TypingScript = parse(&name, bytes)?;
    if trace.format != "typing-script.v1" {
        return Err(invalid(&name, format!("unknown format {:?}", trace.format)));
    }
    if trace.char_ms == 0 {
        return Err(invalid(&name, "char_ms must be above 0".to_owned()));
    }
    for (index, step) in trace.steps.iter().enumerate() {
        if let Some([start, end]) = step.span {
            if start > end || end > step.text.chars().count() {
                return Err(invalid(
                    &name,
                    format!(
                        "step {} span [{start}, {end}) is outside its text",
                        index + 1
                    ),
                ));
            }
        }
    }

    Ok(LoadedAssets {
        glyphs,
        theme,
        scenes,
        trace,
    })
}

/// Verified assets for rendering, kept in memory unless `cache_off` is set.
#[derive(Debug)]
pub struct AssetStore {
    bundle: AssetBundle,
    cache_off: bool,
    cache: OnceCell<Rc<LoadedAssets>>,
    loads: Cell<u64>,
}

impl AssetStore {
    pub fn new(bundle: AssetBundle, cache_off: bool) -> AssetStore {
        AssetStore {
            bundle,
            cache_off,
            cache: OnceCell::new(),
            loads: Cell::new(0),
        }
    }

    pub fn get(&self) -> Result<Rc<LoadedAssets>, AssetError> {
        if !self.cache_off {
            if let Some(hit) = self.cache.get() {
                return Ok(Rc::clone(hit));
            }
        }
        let loaded = Rc::new(load(&self.bundle)?);
        self.loads.set(self.loads.get() + 1);
        if !self.cache_off {
            // The cell is empty here: a hit returned above.
            let _ = self.cache.set(Rc::clone(&loaded));
        }

        Ok(loaded)
    }

    /// How many times the bundle was checked and parsed.
    #[cfg(test)]
    pub fn loads(&self) -> u64 {
        self.loads.get()
    }

    pub fn bundle(&self) -> &AssetBundle {
        &self.bundle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn term_render_builtin_assets_match_their_manifest() {
        let loaded = load(&AssetBundle::builtin()).expect("built-in assets verify");
        assert_eq!(loaded.trace.format, "typing-script.v1");
        assert!(!loaded.trace.steps.is_empty());
        assert_eq!(loaded.theme.sgr(Style::Plain), None);
        assert_eq!(loaded.theme.sgr(Style::Failed), Some("31"));
        assert!(AssetBundle::builtin().total_bytes() < 5 * 1024 * 1024);
    }

    #[test]
    fn term_render_a_tampered_asset_is_refused_with_both_digests() {
        let original = AssetBundle::builtin()
            .file("theme.json")
            .map(<[u8]>::to_vec)
            .expect("theme");
        let tampered = String::from_utf8(original)
            .expect("utf-8")
            .replace("\"31\"", "\"5;31\"");
        let bundle = AssetBundle::builtin().with_file("theme.json", tampered.as_bytes());
        let error = load(&bundle).expect_err("a changed file fails its digest");
        let AssetError::DigestMismatch {
            name,
            expected,
            actual,
        } = &error
        else {
            panic!("expected a digest mismatch, got {error}");
        };
        assert_eq!(name, "theme.json");
        assert_ne!(expected, actual);
        assert!(error.to_string().contains("digest mismatch"), "{error}");

        let store = AssetStore::new(bundle, false);
        assert!(store.get().is_err(), "the store refuses it too");
    }

    #[test]
    fn term_render_an_unlisted_or_missing_asset_is_refused() {
        let extra = AssetBundle::builtin().with_file("extra.json", b"{}");
        assert_eq!(
            load(&extra).expect_err("unlisted"),
            AssetError::Unlisted("extra.json".to_owned())
        );

        let mut missing = AssetBundle::builtin();
        missing.files.retain(|(name, _)| name != "glyphs.json");
        assert_eq!(
            load(&missing).expect_err("missing"),
            AssetError::Missing("glyphs.json".to_owned())
        );
    }

    #[test]
    fn term_render_cache_off_loads_every_time_and_cache_on_once() {
        let cached = AssetStore::new(AssetBundle::builtin(), false);
        let uncached = AssetStore::new(AssetBundle::builtin(), true);
        for _ in 0..3 {
            cached.get().expect("cached");
            uncached.get().expect("uncached");
        }
        assert_eq!(cached.loads(), 1);
        assert_eq!(uncached.loads(), 3);
    }

    #[test]
    fn term_render_glyphs_must_be_one_column() {
        let loaded = load(&AssetBundle::builtin()).expect("assets");
        let mut wide = loaded.glyphs.unicode.clone();
        wide.focus = "設".to_owned();
        assert!(wide.validate("unicode", false).is_err());
        let mut not_ascii = loaded.glyphs.ascii.clone();
        not_ascii.idle = "·".to_owned();
        assert!(not_ascii.validate("ascii", true).is_err());
    }
}
