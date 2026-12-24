//! Advisory complexity evidence for Ask: what the cited application spans construct, which native
//! Laravel mechanism already covers it, Tarpit A to G status and Clever's C2 counts.
//!
//! Only application spans that the compiled evidence pack cites, under `app/`, are read. Each span
//! is first compared with the project file it came from; a span that changed since indexing is
//! reported as stale and never analyzed, so no finding rests on code that is no longer there.
//!
//! The rules are deterministic text checks and claim nothing beyond the cited spans:
//! - `welded_new`: `new Class(` (Clever C2's pattern) where `Class` is an application class
//!   declared in the cited spans and is not an exception.
//! - `single_implementation_interface`: an interface with exactly one implementing class among the
//!   cited spans (Tarpit check E).
//! - `hand_rolled_factory`: a class named `*Factory`, `*Manager`, `*Registry` or `*Locator` that
//!   builds an application class with `new` (Tarpit check E and Clever C2).
//!
//! Findings are advisory. None of them claims that complexity was reduced: no replacement code is
//! compared, and nothing runs.

use std::collections::{BTreeMap, BTreeSet};

use molly_complexity::{ProbeKind, StaticKind, WeldScanner};
use molly_knowledge::app_index::source_span_text;
use molly_knowledge::compiler::parse_source_span;
use molly_knowledge::evidence::EvidenceItem;
use molly_knowledge::namespaces::GraphNamespace;
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::ask::{Reads, citation, inert_text};
use crate::ask_idioms::{CONTAINER, Guide};
use crate::graph_workspace;
use crate::packs::sha256_hex;

const MAX_SITES: usize = 50;
const FACTORY_SUFFIXES: [&str; 4] = ["Factory", "Manager", "Registry", "Locator"];

const TARPIT_CHECKS: [(&str, &str); 7] = [
    ("A", "Derivable stored data"),
    ("B", "Impure decisions"),
    ("C", "Decisions in transport code"),
    ("D", "Hidden ordering"),
    ("E", "Speculative generality"),
    ("F", "Volume"),
    ("G", "Leaky caches and indexes"),
];

const REDUCTION_NOTE: &str = "No replacement code was compared with this code. Molly Ask does not edit code or run tests, so a smaller version is a recommendation until a reviewed change passes the seam's tests, the seven-check Tarpit review and a fresh Clever scan.";

/// The four advisory sections guidance carries.
pub(crate) struct Analysis {
    pub comparisons: Value,
    pub tarpit: Value,
    pub clever: Value,
    pub spans: Value,
}

/// One cited application span and whether it still matches the project file.
struct Span<'a> {
    item: &'a EvidenceItem,
    path: String,
    start_line: usize,
    end_line: usize,
    freshness: &'static str,
}

impl Span<'_> {
    /// The class an item belongs to, from its ID (`application:<kind>:<FQN>[::<method>]`).
    fn symbol_class(&self) -> &str {
        let prefix = format!("application:{}:", self.item.kind);
        let symbol = self.item.id.strip_prefix(&prefix).unwrap_or(&self.item.id);
        short(symbol.split("::").next().unwrap_or(symbol))
    }

    fn line(&self, relative: usize) -> usize {
        self.start_line + relative.saturating_sub(1)
    }

    fn view(&self) -> Value {
        json!({
            "item_id": self.item.id,
            "kind": self.item.kind,
            "path": inert_text(&self.path),
            "lines": format!("L{}-L{}", self.start_line, self.end_line),
            "freshness": self.freshness,
        })
    }
}

fn short(name: &str) -> &str {
    name.rsplit('\\').next().unwrap_or(name)
}

/// Compares a cited span with the project file, the way indexing cut it: a `file` item holds the
/// whole file, every other item the lines of its span.
fn freshness(
    reads: &Reads<'_>,
    item: &EvidenceItem,
    path: &str,
    start: usize,
    end: usize,
) -> &'static str {
    let Ok(target) = graph_workspace::target(reads.root, path) else {
        return "unreadable";
    };
    let Some(bytes) = target.contents else {
        return if target.reason.as_deref() == Some("missing") {
            "missing"
        } else {
            "unreadable"
        };
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return "unreadable";
    };
    let cut = if item.kind == "file" {
        text
    } else {
        source_span_text(&text, start, end)
    };
    let current = inert_text(&cut);
    if sha256_hex(current.as_bytes()) == item.source.sha256 {
        "current"
    } else {
        "stale"
    }
}

fn collect<'a>(reads: &'a Reads<'_>, subjects: &[String]) -> (Vec<Span<'a>>, Vec<String>) {
    let mut spans = Vec::new();
    let mut seen_paths = BTreeSet::new();
    for item in &reads.context.pack.items {
        // Tests are not production code, and placeholder nodes for framework seams or
        // unresolved references hold no source text.
        if item.namespace != GraphNamespace::Application
            || matches!(
                item.kind.as_str(),
                "test" | "framework_seam" | "unresolved" | "route"
            )
        {
            continue;
        }
        let Some(parsed) = parse_source_span(&item.source.span) else {
            continue;
        };
        if !parsed.path.starts_with("app/") {
            continue;
        }
        if !subjects.is_empty() && !subjects.contains(&parsed.path) {
            continue;
        }
        seen_paths.insert(parsed.path.clone());
        let freshness = freshness(
            reads,
            item,
            &parsed.path,
            parsed.start_line,
            parsed.end_line,
        );
        spans.push(Span {
            item,
            path: parsed.path,
            start_line: parsed.start_line,
            end_line: parsed.end_line,
            freshness,
        });
    }
    let missing = subjects
        .iter()
        .filter(|subject| !seen_paths.contains(*subject))
        .map(|subject| inert_text(subject))
        .collect();
    (spans, missing)
}

/// One construction the rules found, before it is written out.
struct Finding {
    construction: &'static str,
    path: String,
    line: usize,
    text: String,
    owner: String,
    subject: String,
    item: Value,
    tarpit: Option<&'static str>,
    clever: bool,
}

impl Finding {
    fn id(&self) -> String {
        format!("{}:{}:{}", self.construction, self.path, self.line)
    }

    fn sentences(&self) -> (String, String, String) {
        let (owner, subject) = (&self.owner, &self.subject);
        match self.construction {
            "welded_new" => (
                format!("{owner} builds {subject} with new."),
                format!(
                    "Type-hint {subject} in {owner}'s constructor or method and let the container build it. The new expression, and any arguments it hard-codes, go away."
                ),
                format!(
                    "Keep the new expression if {subject} is a value object, or needs per-call arguments that no binding can supply."
                ),
            ),
            "single_implementation_interface" => (
                format!("{owner} has one implementation, {subject}, among the cited spans."),
                format!(
                    "Type-hint {subject} directly and remove {owner} and its binding, if nothing outside the cited spans implements it."
                ),
                format!(
                    "Keep {owner} if a second implementation, an external provider boundary, an SDK contract or a test fake depends on it (Tarpit check E). The evidence pack shows only the cited spans."
                ),
            ),
            _ => (
                format!("{owner} builds {subject} with new."),
                format!(
                    "Inject {subject} where {owner} is used and remove {owner}, if it never chooses between implementations."
                ),
                format!(
                    "Keep {owner} if it selects an implementation at run time or supplies arguments the container cannot."
                ),
            ),
        }
    }
}

/// The patterns the construction rules read: a class or interface declaration, and a class
/// with an `implements` list.
struct Patterns {
    declaration: Regex,
    implements: Regex,
}

impl Patterns {
    fn new() -> Option<Self> {
        Some(Self {
            declaration: Regex::new(
                r"(?m)^[ \t]*(?:(?:final|abstract|readonly)[ \t]+)*(class|interface)[ \t]+([A-Za-z_][A-Za-z0-9_]*)",
            )
            .ok()?,
            implements: Regex::new(
                r"\bclass\s+([A-Za-z_][A-Za-z0-9_]*)\b[^{;]*?\bimplements\s+([A-Za-z0-9_\\,\s]+?)\s*\{",
            )
            .ok()?,
        })
    }
}

/// The 1-based line of byte `offset` within `text`.
fn line_of(text: &str, offset: usize) -> usize {
    text[..offset.min(text.len())].matches('\n').count() + 1
}

/// A declaration found in a span, at its absolute line in the project file.
struct Declared {
    path: String,
    line: usize,
    item: Value,
}

fn find(spans: &[&Span<'_>], scanner: &WeldScanner) -> Vec<Finding> {
    let Some(patterns) = Patterns::new() else {
        return Vec::new();
    };
    let mut classes: BTreeSet<String> = BTreeSet::new();
    let mut interfaces: BTreeMap<String, Declared> = BTreeMap::new();
    // Class name to (path, line) of each declaration, per span, in span order.
    let mut owners: Vec<Vec<(usize, String)>> = Vec::new();
    for span in spans {
        let mut declared_here = Vec::new();
        for captures in patterns.declaration.captures_iter(&span.item.content) {
            let (Some(kind), Some(name), Some(whole)) =
                (captures.get(1), captures.get(2), captures.get(0))
            else {
                continue;
            };
            let line = line_of(&span.item.content, whole.end());
            let name = name.as_str().to_owned();
            if kind.as_str() == "interface" {
                interfaces.entry(name.clone()).or_insert_with(|| Declared {
                    path: span.path.clone(),
                    line: span.line(line),
                    item: citation(span.item),
                });
            } else {
                classes.insert(name.clone());
                declared_here.push((line, name));
            }
        }
        if declared_here.is_empty() && span.item.kind != "file" {
            classes.insert(span.symbol_class().to_owned());
        }
        owners.push(declared_here);
    }

    let mut found: BTreeMap<String, Finding> = BTreeMap::new();
    for (span, declared_here) in spans.iter().zip(&owners) {
        for site in scanner.scan(span.item.content.as_bytes(), &[]).welded_new {
            let owner = declared_here
                .iter()
                .rev()
                .find(|(line, _)| *line <= site.line)
                .map_or_else(|| span.symbol_class().to_owned(), |(_, name)| name.clone());
            let built = short(
                site.matched
                    .trim_start_matches("new ")
                    .trim_end_matches('('),
            );
            if !classes.contains(built) || built.ends_with("Exception") || built == owner {
                continue;
            }
            let factory = FACTORY_SUFFIXES
                .iter()
                .any(|suffix| owner.ends_with(suffix));
            let finding = Finding {
                construction: if factory {
                    "hand_rolled_factory"
                } else {
                    "welded_new"
                },
                path: span.path.clone(),
                line: span.line(site.line),
                text: inert_text(&site.matched),
                owner,
                subject: built.to_owned(),
                item: citation(span.item),
                tarpit: factory.then_some("E"),
                clever: true,
            };
            found.entry(finding.id()).or_insert(finding);
        }
    }

    let mut implementations: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for span in spans {
        for captures in patterns.implements.captures_iter(&span.item.content) {
            let (Some(class), Some(list)) = (captures.get(1), captures.get(2)) else {
                continue;
            };
            for name in list.as_str().split(',') {
                let name = short(name.trim());
                if interfaces.contains_key(name) {
                    implementations
                        .entry(name.to_owned())
                        .or_default()
                        .insert(class.as_str().to_owned());
                }
            }
        }
    }
    for (interface, declared) in &interfaces {
        let Some(classes) = implementations.get(interface).filter(|set| set.len() == 1) else {
            continue;
        };
        let Some(class) = classes.iter().next() else {
            continue;
        };
        let finding = Finding {
            construction: "single_implementation_interface",
            path: declared.path.clone(),
            line: declared.line,
            text: format!("interface {interface}"),
            owner: interface.clone(),
            subject: class.clone(),
            item: declared.item.clone(),
            tarpit: Some("E"),
            clever: false,
        };
        found.entry(finding.id()).or_insert(finding);
    }
    found.into_values().collect()
}

fn comparison(finding: &Finding, native: &Value, disclose: bool) -> Value {
    let (description, may_simplify, essential_if) = finding.sentences();
    let compared = native["status"] == "cited";
    json!({
        "id": inert_text(&finding.id()),
        "construction": finding.construction,
        "basis": "advisory",
        "description": inert_text(&description),
        "abstraction": {
            "path": inert_text(&finding.path),
            "line": finding.line,
            "text": if disclose { json!(finding.text) } else { Value::Null },
            "text_withheld": !disclose,
            "span_freshness": "current",
            "citation": finding.item,
        },
        "native": native,
        "status": if compared { "compared" } else { "insufficient_evidence" },
        "missing_evidence": native["missing_evidence"],
        "tarpit": finding.tarpit.map(|check| json!({
            "check": check,
            "candidate": "accidental",
            "confirmed": false,
            "basis": "advisory qualitative judgment",
        })),
        "clever": finding.clever.then(|| json!({ "probe": ProbeKind::WeldedCallSites.key(), "counted": true })),
        "may_simplify": inert_text(&may_simplify),
        "essential_if": inert_text(&essential_if),
        "reduction_verified": false,
        "reduction_note": REDUCTION_NOTE,
    })
}

fn tarpit(evaluated: bool, findings: &[Finding], guide: &Guide) -> Value {
    let e_findings: Vec<String> = findings
        .iter()
        .filter(|finding| finding.tarpit == Some("E"))
        .map(|finding| inert_text(&finding.id()))
        .collect();
    let mut checks = Map::new();
    for (code, title) in TARPIT_CHECKS {
        let check = if code == "E" && evaluated {
            json!({
                "title": title,
                "status": if e_findings.is_empty() { "no_rule_match" } else { "candidates" },
                "finding_ids": e_findings,
                "rule": "One-implementation interfaces and *Factory, *Manager, *Registry or *Locator classes that build application classes with new, within the current cited spans.",
            })
        } else {
            json!({
                "title": title,
                "status": "not_evaluated",
                "finding_ids": [],
                "reason": if code == "E" {
                    "No current cited application span was available to read."
                } else {
                    "Molly Ask has no deterministic rule for this check. The seven-check Tarpit review judges it on a change."
                },
            })
        };
        checks.insert(code.to_owned(), check);
    }
    json!({
        "basis": "advisory qualitative judgment",
        "checks": checks,
        "source": guide_source(guide),
        "note": "Statuses are qualitative and advisory. not_evaluated and no_rule_match are not passes, and no check here is clean. Run Molly's seven-check Tarpit review on the change for a judgment of all seven checks.",
    })
}

fn guide_source(guide: &Guide) -> Value {
    guide.lookup(&["mary-tarpit"]).pop().unwrap_or(Value::Null)
}

fn clever(spans: &[&Span<'_>], skipped: usize, scanner: &WeldScanner, disclose: bool) -> Value {
    let probe = ProbeKind::WeldedCallSites;
    let mut welded: BTreeSet<(String, usize, String)> = BTreeSet::new();
    let mut statics: BTreeSet<(String, usize, String, &'static str)> = BTreeSet::new();
    for span in spans {
        let scan = scanner.scan(span.item.content.as_bytes(), &[]);
        for site in scan.welded_new {
            welded.insert((span.path.clone(), span.line(site.line), site.matched));
        }
        for site in scan.bare_static {
            let kind = match site.kind {
                StaticKind::Facade => "facade",
                StaticKind::Candidate => "candidate",
            };
            statics.insert((span.path.clone(), span.line(site.line), site.matched, kind));
        }
    }
    let facades = statics.iter().filter(|site| site.3 == "facade").count();
    let shown = |matched: &str| {
        if disclose {
            json!(inert_text(matched))
        } else {
            Value::Null
        }
    };
    let mut sites: Vec<Value> = welded
        .iter()
        .map(|(path, line, matched)| json!({"path": inert_text(path), "line": line, "match": shown(matched), "kind": "welded_new"}))
        .chain(statics.iter().map(|(path, line, matched, kind)| {
            json!({"path": inert_text(path), "line": line, "match": shown(matched), "kind": format!("bare_static_{kind}")})
        }))
        .collect();
    let truncated = sites.len() > MAX_SITES;
    sites.truncate(MAX_SITES);
    json!({
        "basis": "advisory measurement",
        "probe": probe.key(),
        "name": probe.name(),
        "prints": probe.prints(),
        "status": if spans.is_empty() { "not_measured" } else { "measured" },
        "scope": "The current cited application spans in the evidence pack, not the configured weld paths.",
        "metrics": {
            "welded_new": welded.len(),
            "bare_static_total": statics.len(),
            "bare_static_facades": facades,
            "bare_static_candidates": statics.len() - facades,
            "spans_scanned": spans.len(),
            "spans_skipped": skipped,
        },
        "sites": sites,
        "sites_truncated": truncated,
        "matches_withheld": !disclose,
        "caveats": probe.caveats(),
        "limitations": [
            "These counts describe the cited spans only. They are measurements, not a quality score, and they are never combined with the Tarpit checks.",
            "Facade imports outside a cited span are not seen, so an imported facade can count as a candidate.",
            "Run molly-core clever welds --enable on the project for the configured weld paths.",
        ],
    })
}

/// Reads the cited application spans and returns the four advisory sections.
pub(crate) fn analyze(reads: &Reads<'_>, subjects: &[String], guide: &Guide) -> Analysis {
    let (spans, missing) = collect(reads, subjects);
    let current: Vec<&Span<'_>> = spans
        .iter()
        .filter(|span| span.freshness == "current")
        .collect();
    let skipped = spans.len() - current.len();
    let scanner = WeldScanner::new().ok();
    let findings = scanner
        .as_ref()
        .map(|scanner| find(&current, scanner))
        .unwrap_or_default();
    let native = CONTAINER.cite(reads.context.pack, guide);
    let comparisons: Vec<Value> = findings
        .iter()
        .map(|finding| comparison(finding, &native, reads.context.disclose_source))
        .collect();
    let clever_value = scanner.as_ref().map_or_else(
        || json!({"basis": "advisory measurement", "status": "not_measured", "reason": "The C2 patterns did not compile."}),
        |scanner| clever(&current, skipped, scanner, reads.context.disclose_source),
    );
    Analysis {
        comparisons: Value::Array(comparisons),
        tarpit: tarpit(!current.is_empty(), &findings, guide),
        clever: clever_value,
        spans: json!({
            "read": spans.iter().map(Span::view).collect::<Vec<_>>(),
            "stale": spans.iter().filter(|span| span.freshness != "current").map(|span| span.item.id.clone()).collect::<Vec<_>>(),
            "subjects_not_cited": missing,
            "rule": "Only application spans under app/ that the evidence pack cites are read, and only spans that still match the project file are analyzed.",
        }),
    }
}
