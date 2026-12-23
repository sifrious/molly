//! Links that Laravel conventions create: routes to middleware, models to tables, views to
//! controls, events to listeners, and similar. They need facts from several files, so they are
//! added after every file has been read on its own.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::json;

use super::{
    ExtractedRef, ExtractedSymbol, FileExtraction, PhpBody, PhpScope, ReceiverTypes,
    ResolutionKind, SourceSpan, TokKind, Token, find_matching_delim, has_extension_ignore_case,
    is_php_assignment, line_starts, parse_qualified_name, php_expression_class, php_expression_end,
    php_parameters, php_part, php_receiver_start, slice_lines, tokenize_php, unquote_str, views,
};

const MODEL_ROOTS: &[&str] = &[
    "Illuminate\\Database\\Eloquent\\Model",
    "Illuminate\\Database\\Eloquent\\Relations\\Pivot",
    "Illuminate\\Foundation\\Auth\\User",
];

const RELATION_METHODS: &[&str] = &[
    "belongsTo",
    "belongsToMany",
    "hasMany",
    "hasManyThrough",
    "hasOne",
    "hasOneThrough",
    "morphMany",
    "morphOne",
    "morphToMany",
    "morphedByMany",
];

const WRITE_METHODS: &[&str] = &[
    "create",
    "createQuietly",
    "decrement",
    "fill",
    "firstOrCreate",
    "firstOrNew",
    "forceCreate",
    "forceFill",
    "increment",
    "insert",
    "insertGetId",
    "insertOrIgnore",
    "update",
    "updateOrCreate",
    "updateOrInsert",
    "updateQuietly",
    "upsert",
];

const READ_METHODS: &[&str] = &[
    "avg",
    "firstWhere",
    "groupBy",
    "max",
    "min",
    "orWhere",
    "orWhereIn",
    "orWhereNotNull",
    "orWhereNull",
    "orderBy",
    "orderByDesc",
    "pluck",
    "sum",
    "value",
    "where",
    "whereBetween",
    "whereDate",
    "whereIn",
    "whereNot",
    "whereNotIn",
    "whereNotNull",
    "whereNull",
];

const ABILITY_METHODS: &[&str] = &[
    "allows",
    "authorize",
    "can",
    "cannot",
    "cant",
    "check",
    "denies",
    "inspect",
];

const REQUEST_METHODS: &[&str] = &[
    "delete",
    "deleteJson",
    "get",
    "getJson",
    "patch",
    "patchJson",
    "post",
    "postJson",
    "put",
    "putJson",
];

const ROUTE_VERBS: &[&str] = &[
    "any",
    "apiResource",
    "delete",
    "get",
    "match",
    "options",
    "patch",
    "post",
    "put",
    "resource",
];

/// Blueprint methods whose first argument is not a new column.
const NOT_COLUMNS: &[&str] = &[
    "charset",
    "collation",
    "comment",
    "engine",
    "foreign",
    "fullText",
    "index",
    "primary",
    "rawIndex",
    "spatialIndex",
    "temporary",
    "unique",
];

struct Route {
    file: usize,
    key: String,
    line: usize,
    verb: String,
    address: String,
    name: Option<String>,
    middleware: Vec<String>,
    handler: Option<String>,
}

#[derive(Clone, Default)]
pub(super) struct RouteGroup {
    prefix: String,
    name: String,
    middleware: Vec<String>,
    controller: Option<String>,
}

/// Facts that rules in one file need from other files.
#[derive(Default)]
pub(super) struct Project {
    classes: BTreeSet<String>,
    pub(super) methods: BTreeSet<String>,
    parents: BTreeMap<String, String>,
    tables: BTreeMap<String, BTreeSet<String>>,
    models: BTreeMap<String, String>,
    middleware: BTreeMap<String, String>,
    policies: BTreeMap<String, String>,
    events: BTreeSet<String>,
    route_names: BTreeMap<String, String>,
    route_addresses: BTreeMap<(String, String), String>,
    pub(super) views: BTreeMap<String, usize>,
    pub(super) components: BTreeMap<String, String>,
}

impl Project {
    pub(super) fn extends(&self, class: &str, root: impl Fn(&str) -> bool) -> bool {
        let mut seen = BTreeSet::new();
        let mut current = class;
        while let Some(parent) = self.parents.get(current) {
            if root(parent) {
                return true;
            }
            if !seen.insert(current) {
                return false;
            }
            current = parent;
        }
        false
    }

    /// `column:table.name`, when `class` is a model whose table declares that column.
    fn column(&self, class: &str, name: &str) -> Option<String> {
        let table = self.models.get(class)?;
        let name = match name.split_once('.') {
            Some((prefix, column)) if prefix == table => column,
            Some(_) => return None,
            None => name,
        };
        self.tables
            .get(table)?
            .contains(name)
            .then(|| format!("column:{table}.{name}"))
    }

    /// The policy method that decides `ability` for a model class.
    fn policy_method(&self, model: &str, ability: &str) -> Option<String> {
        let key = format!("{}::{}", self.policies.get(model)?, camel(ability));
        self.methods.contains(&key).then_some(key)
    }

    pub(super) fn component_view(&self, component: &str) -> Option<String> {
        // `<x-shop::badge>` names a component from the package registered as `shop`.
        let (package, component) = match component.split_once("::") {
            Some((package, component)) => (format!("{package}::"), component),
            None => (String::new(), component),
        };
        let last = component.rsplit('.').next().unwrap_or(component);
        [
            format!("{package}components.{component}"),
            format!("{package}components.{component}.index"),
            format!("{package}components.{component}.{last}"),
        ]
        .into_iter()
        .find(|view| self.views.contains_key(view))
    }
}

pub(super) struct SourceFile<'a> {
    pub(super) path: &'a str,
    pub(super) source: &'a str,
    starts: Vec<usize>,
    pub(super) tokens: Vec<Token>,
}

impl SourceFile<'_> {
    fn is_test(&self) -> bool {
        self.path.starts_with("tests/")
    }
}

/// Collects new nodes and links for one file.
pub(super) struct Links<'a> {
    file: &'a SourceFile<'a>,
    pub(super) symbols: Vec<ExtractedSymbol>,
    refs: Vec<ExtractedRef>,
    /// Ends of `unresolved_call` keys that a rule has explained.
    explained: BTreeSet<(String, String)>,
}

impl<'a> Links<'a> {
    fn new(file: &'a SourceFile<'a>) -> Self {
        Self {
            file,
            symbols: Vec::new(),
            refs: Vec::new(),
            explained: BTreeSet::new(),
        }
    }

    fn span(&self, line: usize) -> (String, SourceSpan) {
        let (content, start_byte, end_byte) =
            slice_lines(self.file.source, &self.file.starts, line, line);
        let span = SourceSpan {
            start_line: line,
            end_line: line,
            start_byte,
            end_byte,
        };
        (content, span)
    }

    pub(super) fn node(&mut self, kind: &str, key: &str, line: usize) {
        let (content, span) = self.span(line);
        self.symbols.push(ExtractedSymbol {
            kind: kind.to_string(),
            key: key.to_string(),
            label: key
                .split_once(':')
                .map_or(key, |(_, name)| name)
                .to_string(),
            file_path: self.file.path.to_string(),
            span,
            content,
            parent_key: Some(format!("file:{}", self.file.path)),
            metadata: BTreeMap::new(),
        });
    }

    pub(super) fn link(&mut self, relation: &str, from: &str, to: &str, line: usize) {
        let (_, span) = self.span(line);
        self.refs.push(ExtractedRef {
            from_key: from.to_string(),
            relation: relation.to_string(),
            target_key: to.to_string(),
            resolution: ResolutionKind::Static,
            reason: Some("laravel_convention".to_string()),
            file_path: self.file.path.to_string(),
            span,
        });
    }

    pub(super) fn declare(&mut self, kind: &str, key: &str, line: usize) {
        self.node(kind, key, line);
        self.link("declares", &format!("file:{}", self.file.path), key, line);
    }

    fn explain(&mut self, owner: &str, call: &Token) {
        self.explained.insert((
            owner.to_string(),
            format!(":{}:L{}:{}", self.file.path, call.start_line, call.text),
        ));
    }
}

pub(super) fn add_links(
    sources: &BTreeMap<String, &str>,
    extractions: &mut [(&str, FileExtraction)],
) {
    let files: Vec<SourceFile<'_>> = extractions
        .iter()
        .map(|(path, _)| {
            let source = sources[*path];
            SourceFile {
                path,
                source,
                starts: line_starts(source),
                tokens: if has_extension_ignore_case(path, "php") {
                    tokenize_php(php_part(path, source))
                } else {
                    Vec::new()
                },
            }
        })
        .collect();
    let extracted: Vec<&FileExtraction> = extractions.iter().map(|(_, e)| e).collect();
    let mut links: Vec<Links<'_>> = files.iter().map(Links::new).collect();

    let mut project = Project::default();
    collect_classes(&files, &extracted, &mut project);
    collect_migrations(&files, &extracted, &mut project, &mut links);
    collect_models(&files, &extracted, &mut project, &mut links);
    collect_registrations(&files, &extracted, &mut project, &mut links);
    let routes = collect_routes(&files, &extracted, &mut project);
    link_routes(&routes, &project, &mut links);

    for (index, file) in files.iter().enumerate() {
        link_classes(file, extracted[index], &project, &mut links[index]);
        link_config_keys(file, &mut links[index]);
        link_schedule(file, extracted[index], &mut links[index]);
        for body in &extracted[index].bodies {
            link_body(
                &file.tokens,
                body,
                scope_of(extracted[index], body.class_fqn.as_deref()),
                &project,
                &mut links[index],
            );
        }
    }
    views::link_views(&files, &extracted, &project, &mut links);

    let added: Vec<_> = links
        .into_iter()
        .map(|l| (l.symbols, l.refs, l.explained))
        .collect();
    let routes_by_key: BTreeMap<&str, &Route> =
        routes.iter().map(|r| (r.key.as_str(), r)).collect();
    for ((_, extraction), (symbols, refs, explained)) in extractions.iter_mut().zip(added) {
        extraction.refs.retain(|r| match r.relation.as_str() {
            "unresolved_call" => !explained
                .iter()
                .any(|(owner, end)| *owner == r.from_key && r.target_key.ends_with(end)),
            "unresolved_route" => !refs
                .iter()
                .any(|added| added.relation == "routes_to" && added.from_key == r.from_key),
            _ => true,
        });
        for r in &mut extraction.refs {
            if r.relation == "dispatches" && project.events.contains(&r.target_key) {
                r.relation = "emits".to_string();
            }
        }
        extraction.symbols.extend(symbols);
        extraction.refs.extend(refs);
        for symbol in &mut extraction.symbols {
            if symbol.kind == "route"
                && let Some(route) = routes_by_key.get(symbol.key.as_str())
            {
                symbol
                    .metadata
                    .insert("address".to_string(), json!(route.address));
                if let Some(name) = &route.name {
                    symbol
                        .metadata
                        .insert("route_name".to_string(), json!(name));
                }
            }
        }
    }
}

pub(super) fn scope_of<'a>(extraction: &'a FileExtraction, class: Option<&'a str>) -> PhpScope<'a> {
    PhpScope {
        class_fqn: class,
        // One file can hold several namespaces; the class name says which one applies.
        current_ns: class
            .filter(|class| !class.starts_with("anonymous@"))
            .map_or(extraction.namespace.as_str(), |class| {
                class
                    .rsplit_once('\\')
                    .map_or("", |(namespace, _)| namespace)
            }),
        imports: &extraction.imports,
    }
}

// ---------------------------------------------------------------------------
// Reading small PHP expressions
// ---------------------------------------------------------------------------

/// The text of a string literal, or `None` when it is built from variables.
pub(super) fn literal(token: &Token) -> Option<String> {
    let interpolated = token.text.starts_with('"') && token.text.contains('$');
    (token.kind == TokKind::Str && !interpolated)
        .then(|| unquote_str(&token.text).replace("\\\\", "\\"))
}

/// Token ranges of the comma-separated items between two delimiters.
fn items(tokens: &[Token], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = open + 1;
    while start < close {
        let end = php_expression_end(tokens, start, close);
        if end > start {
            found.push((start, end));
        }
        start = end + 1;
    }
    found
}

pub(super) fn arguments(tokens: &[Token], open: usize) -> Vec<(usize, usize)> {
    items(tokens, open, find_matching_delim(tokens, open, "(", ")"))
}

/// The string literal that is the whole of one argument.
pub(super) fn literal_argument(tokens: &[Token], open: usize, position: usize) -> Option<String> {
    let (start, end) = *arguments(tokens, open).get(position)?;
    (end == start + 1).then(|| literal(&tokens[start]))?
}

/// Splits `key => value` into the index of `=>`, ignoring arrows nested in the value.
fn arrow_in(tokens: &[Token], start: usize, end: usize) -> Option<usize> {
    let mut idx = start;
    while idx < end {
        idx = match tokens[idx].text.as_str() {
            "=>" => return Some(idx),
            "(" => find_matching_delim(tokens, idx, "(", ")") + 1,
            "[" => find_matching_delim(tokens, idx, "[", "]") + 1,
            "fn" | "function" => return None,
            _ => idx + 1,
        };
    }
    None
}

/// Entries of an array literal with string keys, as the key token and the value's range.
pub(super) fn keyed_entries(tokens: &[Token], open: usize) -> Vec<(usize, usize, usize)> {
    let close = find_matching_delim(tokens, open, "[", "]");
    items(tokens, open, close)
        .into_iter()
        .filter_map(|(start, end)| {
            let arrow = arrow_in(tokens, start, end)?;
            (arrow == start + 1 && tokens[start].kind == TokKind::Str).then_some((
                start,
                arrow + 1,
                end,
            ))
        })
        .collect()
}

/// `Foo::class` as the whole range.
pub(super) fn class_constant(
    tokens: &[Token],
    start: usize,
    end: usize,
    scope: PhpScope<'_>,
) -> Option<String> {
    let (name, next) = parse_qualified_name(tokens, start);
    (!name.is_empty()
        && next + 2 == end
        && tokens[next].text == "::"
        && tokens[next + 1].text == "class")
        .then(|| scope.resolve(&name))?
}

/// Index of the first token of the class name that ends just before `end`.
pub(super) fn name_start(tokens: &[Token], end: usize, floor: usize) -> usize {
    let mut start = end;
    // `return \Foo::bar()` has a space before the name, and a name has none inside.
    let joined = |at: usize| at == end || tokens[at - 1].end_byte == tokens[at].start_byte;
    while start > floor
        && joined(start)
        && (tokens[start - 1].text == "\\"
            || (tokens[start - 1].kind == TokKind::Ident
                && (start == end || tokens[start].text == "\\")))
    {
        start -= 1;
    }
    start
}

/// True when the identifier at `idx` is called as a plain function.
pub(super) fn is_function_call(tokens: &[Token], idx: usize) -> bool {
    tokens[idx].kind == TokKind::Ident
        && tokens.get(idx + 1).is_some_and(|t| t.text == "(")
        && !(idx > 0
            && matches!(
                tokens[idx - 1].text.as_str(),
                "->" | "::" | "function" | "new"
            ))
}

pub(super) fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.chars() {
        if matches!(c, '-' | '_' | ' ') {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// `OrderPage` to `order-page` or `order_page`.
fn separated(name: &str, separator: char) -> String {
    let mut out = String::new();
    for (idx, c) in name.char_indices() {
        if c.is_uppercase() {
            if idx > 0 {
                out.push(separator);
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// Laravel's default table name, covering regular English plurals and common irregular ones.
fn plural(word: &str) -> String {
    let (head, last) = match word.rfind('_') {
        Some(at) => word.split_at(at + 1),
        None => ("", word),
    };
    let last = match last {
        "person" => "people".to_string(),
        "child" => "children".to_string(),
        "man" | "woman" => last.replace("an", "en"),
        "equipment" | "information" | "media" | "metadata" | "news" | "series" | "feedback" => {
            last.to_string()
        }
        _ if last.ends_with('y') && !["ay", "ey", "oy", "uy"].iter().any(|e| last.ends_with(e)) => {
            format!("{}ies", &last[..last.len() - 1])
        }
        _ if ["s", "x", "z", "ch", "sh"]
            .iter()
            .any(|e| last.ends_with(e)) =>
        {
            format!("{last}es")
        }
        _ => format!("{last}s"),
    };
    format!("{head}{last}")
}

pub(super) fn short_name(class: &str) -> &str {
    class.rsplit('\\').next().unwrap_or(class)
}

// ---------------------------------------------------------------------------
// Facts shared between files
// ---------------------------------------------------------------------------

fn collect_classes(files: &[SourceFile<'_>], extracted: &[&FileExtraction], project: &mut Project) {
    let package = files.iter().find_map(package_view_name);
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        if let Some(name) = file
            .path
            .strip_prefix("resources/views/")
            .and_then(|p| p.strip_suffix(".blade.php"))
        {
            let name = name.replace('/', ".");
            let name = match &package {
                Some(package) => format!("{package}::{name}"),
                None => name,
            };
            project.views.insert(name, index);
        }
        for class in &extraction.classes {
            project.classes.insert(class.fqn.clone());
            if let Some(parent) = &class.extends {
                project.parents.insert(class.fqn.clone(), parent.clone());
            }
            if class.fqn.contains("\\Events\\") {
                project.events.insert(class.fqn.clone());
            }
            if let Some(name) = class
                .fqn
                .strip_prefix("App\\Livewire\\")
                .or_else(|| class.fqn.strip_prefix("App\\Http\\Livewire\\"))
            {
                let alias: Vec<_> = name.split('\\').map(|p| separated(p, '-')).collect();
                project
                    .components
                    .insert(alias.join("."), class.fqn.clone());
            }
        }
        project.methods.extend(
            extraction
                .symbols
                .iter()
                .filter(|s| matches!(s.kind.as_str(), "method" | "test") && s.key.contains("::"))
                .map(|s| s.key.clone()),
        );
    }
}

/// The name a package gives its views in `loadViewsFrom(__DIR__.'/../resources/views', 'shop')`.
fn package_view_name(file: &SourceFile<'_>) -> Option<String> {
    let tokens = &file.tokens;
    (0..tokens.len()).find_map(|idx| {
        if file.is_test()
            || tokens[idx].text != "loadViewsFrom"
            || tokens.get(idx + 1).is_none_or(|t| t.text != "(")
        {
            return None;
        }
        let (start, end) = *arguments(tokens, idx + 1).first()?;
        let path = literal(&tokens[end - 1]).filter(|_| end > start)?;
        path.ends_with("resources/views")
            .then(|| literal_argument(tokens, idx + 1, 1))?
    })
}

fn collect_migrations(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &mut Project,
    links: &mut [Links<'_>],
) {
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        if !file.path.starts_with("database/migrations/") {
            continue;
        }
        let tokens = &file.tokens;
        for body in extraction
            .bodies
            .iter()
            .filter(|b| !b.owner_key.ends_with("::down"))
        {
            let scope = scope_of(extraction, body.class_fqn.as_deref());
            for idx in body.start..body.end.saturating_sub(3) {
                let creates = tokens[idx + 2].text == "create";
                if tokens[idx].text != "Schema"
                    || tokens[idx + 1].text != "::"
                    || !(creates || tokens[idx + 2].text == "table")
                    || tokens[idx + 3].text != "("
                {
                    continue;
                }
                let Some(table) = literal_argument(tokens, idx + 3, 0) else {
                    continue;
                };
                let table_key = format!("table:{table}");
                if creates {
                    links[index].declare("table", &table_key, tokens[idx].start_line);
                }
                let columns = project.tables.entry(table.clone()).or_default();
                for (column, line) in blueprint_columns(tokens, idx + 3, scope) {
                    let column_key = format!("column:{table}.{column}");
                    links[index].node("table", &table_key, tokens[idx].start_line);
                    links[index].node("column", &column_key, line);
                    links[index].link("has_column", &table_key, &column_key, line);
                    columns.insert(column);
                }
            }
        }
    }
}

/// Columns added on the Blueprint variable inside the `Schema::create` call opened at `open`.
fn blueprint_columns(tokens: &[Token], open: usize, scope: PhpScope<'_>) -> Vec<(String, usize)> {
    let close = find_matching_delim(tokens, open, "(", ")");
    let Some(blueprint) = (open..close)
        .find(|&k| matches!(tokens[k].text.as_str(), "function" | "fn"))
        .and_then(|k| (k + 1..close).find(|&k| tokens[k].kind == TokKind::Var))
    else {
        return Vec::new();
    };
    let variable = &tokens[blueprint].text;
    let mut columns = Vec::new();
    for idx in blueprint + 1..close.saturating_sub(3) {
        if tokens[idx].text != *variable
            || tokens[idx + 1].text != "->"
            || tokens[idx + 3].text != "("
        {
            continue;
        }
        let method = tokens[idx + 2].text.as_str();
        let line = tokens[idx + 2].start_line;
        let first = literal_argument(tokens, idx + 3, 0);
        let names: Vec<String> = match method {
            "id" => vec![first.unwrap_or_else(|| "id".to_string())],
            "timestamps" | "timestampsTz" | "nullableTimestamps" => {
                vec!["created_at".to_string(), "updated_at".to_string()]
            }
            "softDeletes" | "softDeletesTz" => {
                vec![first.unwrap_or_else(|| "deleted_at".to_string())]
            }
            "rememberToken" => vec!["remember_token".to_string()],
            "morphs" | "nullableMorphs" | "uuidMorphs" | "nullableUuidMorphs" | "ulidMorphs"
            | "nullableUlidMorphs" => first
                .map(|name| vec![format!("{name}_type"), format!("{name}_id")])
                .unwrap_or_default(),
            "foreignIdFor" => arguments(tokens, idx + 3)
                .first()
                .and_then(|&(start, end)| class_constant(tokens, start, end, scope))
                .map(|class| {
                    let default = format!("{}_id", separated(short_name(&class), '_'));
                    vec![literal_argument(tokens, idx + 3, 1).unwrap_or(default)]
                })
                .unwrap_or_default(),
            _ if method.starts_with("drop")
                || method.starts_with("rename")
                || NOT_COLUMNS.contains(&method) =>
            {
                Vec::new()
            }
            _ => first.into_iter().collect(),
        };
        columns.extend(names.into_iter().map(|name| (name, line)));
    }
    columns
}

fn collect_models(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &mut Project,
    links: &mut [Links<'_>],
) {
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        for class in &extraction.classes {
            if !project.extends(&class.fqn, |parent| MODEL_ROOTS.contains(&parent)) {
                continue;
            }
            let table = property_value(&file.tokens, class.start, class.end, "$table")
                .and_then(|value| literal(&file.tokens[value]))
                .unwrap_or_else(|| plural(&separated(short_name(&class.fqn), '_')));
            if project.tables.contains_key(&table) {
                let line = class_line(extraction, &class.fqn);
                links[index].link("persists_in", &class.fqn, &format!("table:{table}"), line);
                project.models.insert(class.fqn.clone(), table);
            }
        }
    }
}

pub(super) fn class_line(extraction: &FileExtraction, class: &str) -> usize {
    extraction
        .symbols
        .iter()
        .find(|s| s.key == class)
        .map_or(1, |s| s.span.start_line)
}

/// Index where the default value of a class property starts.
fn property_value(tokens: &[Token], start: usize, end: usize, name: &str) -> Option<usize> {
    let mut idx = start;
    while idx < end {
        if tokens[idx].text == "{" {
            idx = find_matching_delim(tokens, idx, "{", "}") + 1;
            continue;
        }
        if tokens[idx].text == name && is_php_assignment(tokens, idx + 1, end) {
            return Some(idx + 2);
        }
        idx += 1;
    }
    None
}

/// Middleware aliases, policies, and event listeners that providers and bootstrap files register.
fn collect_registrations(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &mut Project,
    links: &mut [Links<'_>],
) {
    let mut policies = Vec::new();
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        if file.is_test() {
            continue;
        }
        let tokens = &file.tokens;
        let scope = scope_of(extraction, None);
        for idx in 0..tokens.len().saturating_sub(3) {
            let aliases = match tokens[idx].text.as_str() {
                "alias"
                    if file.path == "bootstrap/app.php"
                        && tokens[idx + 1].text == "("
                        && tokens[idx + 2].text == "[" =>
                {
                    Some(idx + 2)
                }
                "$middlewareAliases" | "$routeMiddleware"
                    if tokens[idx + 1].text == "=" && tokens[idx + 2].text == "[" =>
                {
                    Some(idx + 2)
                }
                _ => None,
            };
            for (key, start, end) in
                aliases.map_or_else(Vec::new, |open| keyed_entries(tokens, open))
            {
                if let (Some(alias), Some(class)) = (
                    literal(&tokens[key]),
                    class_constant(tokens, start, end, scope),
                ) {
                    project.middleware.insert(alias, class);
                }
            }

            if tokens[idx].text == "Livewire"
                && tokens[idx + 2].text == "component"
                && tokens[idx + 3].text == "("
                && let Some(alias) = literal_argument(tokens, idx + 3, 0)
                && let Some(&(start, end)) = arguments(tokens, idx + 3).get(1)
                && let Some(class) = class_constant(tokens, start, end, scope)
            {
                project.components.insert(alias, class);
            }

            let registers = match (tokens[idx].text.as_str(), tokens[idx + 2].text.as_str()) {
                ("Gate", "policy") => Some(true),
                ("Event", "listen") => Some(false),
                _ => None,
            };
            let Some(is_policy) = registers else { continue };
            if tokens[idx + 1].text != "::" || tokens[idx + 3].text != "(" {
                continue;
            }
            let classes: Vec<_> = arguments(tokens, idx + 3)
                .into_iter()
                .filter_map(|(start, end)| class_constant(tokens, start, end, scope))
                .collect();
            let [subject, handler] = classes.as_slice() else {
                continue;
            };
            let line = tokens[idx].start_line;
            if is_policy {
                policies.push((subject.clone(), handler.clone(), index, line));
            } else if project.methods.contains(&format!("{handler}::handle")) {
                let method = format!("{handler}::handle");
                links[index].link("listens_to", &method, subject, line);
                project.events.insert(subject.clone());
            }
        }

        for class in &extraction.classes {
            // Laravel finds `Policies\OrderPolicy` for `Models\Order` without registration.
            let model = class
                .fqn
                .strip_suffix("Policy")
                .filter(|name| name.contains("\\Policies\\"))
                .map(|name| name.replacen("\\Policies\\", "\\Models\\", 1));
            if let Some(model) = model.filter(|m| project.classes.contains(m)) {
                let line = class_line(extraction, &class.fqn);
                policies.push((model, class.fqn.clone(), index, line));
            }
            if class.fqn.contains("\\Listeners\\") {
                link_listener(file, extraction, &class.fqn, project, &mut links[index]);
            }
        }
    }
    for (model, policy, index, line) in policies {
        links[index].link("guards", &policy, &model, line);
        project.policies.entry(model).or_insert(policy);
    }
}

/// Laravel finds listeners by the class of the first `handle` or `__invoke` parameter.
fn link_listener(
    file: &SourceFile<'_>,
    extraction: &FileExtraction,
    class: &str,
    project: &mut Project,
    links: &mut Links<'_>,
) {
    for body in extraction.bodies.iter().filter(|b| {
        b.owner_key == format!("{class}::handle") || b.owner_key == format!("{class}::__invoke")
    }) {
        let scope = scope_of(extraction, Some(class));
        let event = php_parameters(&file.tokens, body.declared_from + 2, scope)
            .into_iter()
            .next()
            .and_then(|parameter| parameter.class);
        if let Some(event) = event {
            let line = file.tokens[body.declared_from].start_line;
            links.link("listens_to", &body.owner_key, &event, line);
            project.events.insert(event);
        }
    }
}

// ---------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------

fn collect_routes(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &mut Project,
) -> Vec<Route> {
    let mut routes = Vec::new();
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        let routes_file =
            |name: &str| file.path == name || file.path.ends_with(&format!("/{name}"));
        if !file.path.starts_with("routes/") && !file.path.contains("/routes/") {
            continue;
        }
        let group = RouteGroup {
            prefix: if routes_file("routes/api.php") {
                "api".to_string()
            } else {
                String::new()
            },
            ..RouteGroup::default()
        };
        walk_routes(
            &file.tokens,
            0,
            file.tokens.len(),
            &group,
            index,
            scope_of(extraction, None),
            &mut routes,
        );
    }
    for route in &routes {
        if let Some(name) = &route.name {
            project
                .route_names
                .entry(name.clone())
                .or_insert_with(|| route.key.clone());
        }
        project
            .route_addresses
            .entry((route.verb.clone(), route.address.clone()))
            .or_insert_with(|| route.key.clone());
    }
    routes
}

/// Reads `Route::...` chains, carrying prefix, name, middleware, and controller into groups.
fn walk_routes(
    tokens: &[Token],
    start: usize,
    end: usize,
    group: &RouteGroup,
    file: usize,
    scope: PhpScope<'_>,
    routes: &mut Vec<Route>,
) {
    let mut idx = start;
    while idx + 3 < end {
        if tokens[idx].text != "Route"
            || tokens[idx + 1].text != "::"
            || tokens[idx + 3].text != "("
        {
            idx += 1;
            continue;
        }
        let first = idx;
        let mut calls = Vec::new();
        let mut at = idx + 1;
        while at + 2 < end
            && matches!(tokens[at].text.as_str(), "::" | "->")
            && tokens[at + 2].text == "("
        {
            let close = find_matching_delim(tokens, at + 2, "(", ")");
            calls.push((at + 1, close));
            at = close + 1;
        }
        idx = at;

        let mut inner = group.clone();
        let mut verb = None;
        let mut nested = None;
        for &(method, close) in &calls {
            let open = method + 1;
            match tokens[method].text.as_str() {
                "prefix" => {
                    if let Some(prefix) = literal_argument(tokens, open, 0) {
                        inner.prefix = join_address(&inner.prefix, &prefix);
                    }
                }
                "name" | "as" => {
                    if let Some(name) = literal_argument(tokens, open, 0) {
                        inner.name.push_str(&name);
                    }
                }
                "middleware" => {
                    inner
                        .middleware
                        .extend(middleware_names(tokens, open, close, scope));
                }
                "controller" => {
                    inner.controller = arguments(tokens, open)
                        .first()
                        .and_then(|&(start, end)| class_constant(tokens, start, end, scope));
                }
                "group" => {
                    if tokens[open + 1].text == "[" {
                        for (key, start, end) in keyed_entries(tokens, open + 1) {
                            match literal(&tokens[key]).as_deref() {
                                Some("prefix") => {
                                    if let Some(prefix) = literal(&tokens[start]) {
                                        inner.prefix = join_address(&inner.prefix, &prefix);
                                    }
                                }
                                Some("as") => {
                                    inner
                                        .name
                                        .push_str(&literal(&tokens[start]).unwrap_or_default());
                                }
                                Some("middleware") => inner.middleware.extend(middleware_names(
                                    tokens,
                                    start - 1,
                                    end,
                                    scope,
                                )),
                                _ => {}
                            }
                        }
                    }
                    nested = Some((open + 1, close));
                }
                name if verb.is_none() && ROUTE_VERBS.contains(&name) => verb = Some(method),
                _ => {}
            }
        }
        if let Some((start, end)) = nested {
            walk_routes(tokens, start, end, &inner, file, scope, routes);
            continue;
        }
        let Some(verb) = verb else { continue };
        let position = usize::from(tokens[verb].text == "match");
        let Some(uri) = literal_argument(tokens, verb + 1, position) else {
            continue;
        };
        let line = tokens[first].start_line;
        let name = (inner.name != group.name).then(|| inner.name.clone());
        let method = tokens[verb].text.to_ascii_uppercase();
        routes.push(Route {
            file,
            key: format!("route:{method}:{uri}:L{line}"),
            line,
            address: join_address(&inner.prefix, &uri),
            verb: method,
            name,
            handler: route_handler(tokens, verb + 1, position + 1, &inner, scope),
            middleware: inner.middleware,
        });
    }
}

fn join_address(prefix: &str, uri: &str) -> String {
    let joined = format!("{}/{}", prefix.trim_matches('/'), uri.trim_matches('/'));
    format!("/{}", joined.trim_matches('/'))
}

fn middleware_names(
    tokens: &[Token],
    open: usize,
    close: usize,
    scope: PhpScope<'_>,
) -> Vec<String> {
    let mut names = Vec::new();
    for (start, end) in items(tokens, open, close) {
        if tokens[start].text == "[" {
            let inner = find_matching_delim(tokens, start, "[", "]");
            names.extend(middleware_names(tokens, start, inner, scope));
        } else if let Some(class) = class_constant(tokens, start, end, scope) {
            names.push(format!("\\{class}"));
        } else if let Some(alias) = literal(&tokens[start]) {
            names.push(alias.split(':').next().unwrap_or_default().to_string());
        }
    }
    names
}

pub(super) fn route_handler(
    tokens: &[Token],
    open: usize,
    position: usize,
    group: &RouteGroup,
    scope: PhpScope<'_>,
) -> Option<String> {
    let (start, end) = *arguments(tokens, open).get(position)?;
    if let Some(class) = class_constant(tokens, start, end, scope) {
        return Some(format!("{class}::__invoke"));
    }
    if tokens[start].text == "[" {
        let parts = items(tokens, start, find_matching_delim(tokens, start, "[", "]"));
        let [class, method] = parts.as_slice() else {
            return None;
        };
        let class = class_constant(tokens, class.0, class.1, scope)?;
        return Some(format!("{class}::{}", literal(&tokens[method.0])?));
    }
    let method = literal(&tokens[start]).filter(|_| end == start + 1)?;
    match &group.controller {
        Some(class) => Some(format!("{class}::{method}")),
        None => method
            .split_once('@')
            .map(|(class, method)| format!("{class}::{method}")),
    }
}

fn link_routes(routes: &[Route], project: &Project, links: &mut [Links<'_>]) {
    for route in routes {
        let links = &mut links[route.file];
        links.declare("route", &route.key, route.line);
        if let Some(symbol) = links.symbols.last_mut() {
            symbol.label = format!("{} {}", route.verb, route.address);
            symbol
                .metadata
                .insert("http_verb".to_string(), json!(route.verb));
        }
        if let Some(handler) = &route.handler {
            links.link("routes_to", &route.key, handler, route.line);
        }
        for name in &route.middleware {
            let class = match name.strip_prefix('\\') {
                Some(class) => Some(class),
                None => project.middleware.get(name).map(String::as_str),
            };
            if let Some(class) = class {
                links.link("passes_through", &route.key, class, route.line);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Classes, configuration, and schedules
// ---------------------------------------------------------------------------

fn link_classes(
    file: &SourceFile<'_>,
    extraction: &FileExtraction,
    project: &Project,
    links: &mut Links<'_>,
) {
    let tokens = &file.tokens;
    for class in &extraction.classes {
        let scope = scope_of(extraction, Some(&class.fqn));
        if class.declaration == "enum" {
            let mut idx = class.start;
            while idx + 1 < class.end {
                if tokens[idx].text == "{" {
                    idx = find_matching_delim(tokens, idx, "{", "}");
                } else if tokens[idx].text == "case" {
                    let key = format!("enum_case:{}::{}", class.fqn, tokens[idx + 1].text);
                    links.node("enum_case", &key, tokens[idx].start_line);
                    links.link("declares", &class.fqn, &key, tokens[idx].start_line);
                }
                idx += 1;
            }
        }

        if let Some(value) = property_value(tokens, class.start, class.end, "$casts") {
            link_casts(tokens, value, &class.fqn, scope, project, links);
        }
        if let Some(body) = method_body(extraction, &class.fqn, "casts")
            && let Some(value) = (body.start..body.end).find(|&k| tokens[k].text == "return")
        {
            link_casts(tokens, value + 1, &class.fqn, scope, project, links);
        }

        if let Some(value) = property_value(tokens, class.start, class.end, "$signature")
            && let Some(signature) = literal(&tokens[value])
            && let Some(name) = signature.split_whitespace().next()
        {
            let key = format!("command:{name}");
            links.declare("command", &key, tokens[value].start_line);
            let handle = format!("{}::handle", class.fqn);
            if project.methods.contains(&handle) {
                links.link("runs", &key, &handle, tokens[value].start_line);
            }
        }
    }
}

fn method_body<'a>(extraction: &'a FileExtraction, class: &str, name: &str) -> Option<&'a PhpBody> {
    let key = format!("{class}::{name}");
    extraction.bodies.iter().find(|b| b.owner_key == key)
}

fn link_casts(
    tokens: &[Token],
    value: usize,
    class: &str,
    scope: PhpScope<'_>,
    project: &Project,
    links: &mut Links<'_>,
) {
    if tokens.get(value).is_none_or(|t| t.text != "[") {
        return;
    }
    for (key, start, end) in keyed_entries(tokens, value) {
        if let Some(column) = literal(&tokens[key]).and_then(|name| project.column(class, &name))
            && let Some(cast) = class_constant(tokens, start, end, scope)
        {
            links.link("casts_to", &column, &cast, tokens[key].start_line);
        }
    }
}

fn link_config_keys(file: &SourceFile<'_>, links: &mut Links<'_>) {
    let Some(name) = file
        .path
        .strip_prefix("config/")
        .and_then(|p| p.strip_suffix(".php"))
    else {
        return;
    };
    let tokens = &file.tokens;
    let root = (0..tokens.len().saturating_sub(1))
        .rfind(|&k| tokens[k].text == "return" && tokens[k + 1].text == "[");
    if let Some(root) = root {
        declare_config_keys(tokens, root + 1, &name.replace('/', "."), links);
    }
}

fn declare_config_keys(tokens: &[Token], open: usize, prefix: &str, links: &mut Links<'_>) {
    for (key, start, _) in keyed_entries(tokens, open) {
        let Some(name) = literal(&tokens[key]) else {
            continue;
        };
        let path = format!("{prefix}.{name}");
        links.declare(
            "config_key",
            &format!("config_key:{path}"),
            tokens[key].start_line,
        );
        if tokens[start].text == "[" {
            declare_config_keys(tokens, start, &path, links);
        }
    }
}

/// `Schedule::command(...)`, `$schedule->command(...)`, and the same for jobs.
fn link_schedule(file: &SourceFile<'_>, extraction: &FileExtraction, links: &mut Links<'_>) {
    let tokens = &file.tokens;
    let scope = scope_of(extraction, None);
    for idx in 1..tokens.len().saturating_sub(3) {
        let on_schedule = matches!(tokens[idx - 1].text.as_str(), "Schedule" | "$schedule")
            && matches!(tokens[idx].text.as_str(), "::" | "->")
            && tokens[idx + 2].text == "(";
        if !on_schedule {
            continue;
        }
        let Some(&(start, end)) = arguments(tokens, idx + 2).first() else {
            continue;
        };
        let target = match tokens[idx + 1].text.as_str() {
            "command" => literal(&tokens[start])
                .and_then(|c| c.split_whitespace().next().map(|n| format!("command:{n}")))
                .or_else(|| class_constant(tokens, start, end, scope)),
            "job" => php_expression_class(tokens, start, end, scope, &ReceiverTypes::default()),
            _ => None,
        };
        let owner = extraction
            .bodies
            .iter()
            .find(|b| (b.start..b.end).contains(&idx))
            .map_or_else(|| format!("file:{}", file.path), |b| b.owner_key.clone());
        if let Some(target) = target {
            links.link("schedules", &owner, &target, tokens[idx].start_line);
        }
    }
}

// ---------------------------------------------------------------------------
// Method, test, and view expressions
// ---------------------------------------------------------------------------

/// The class a call chain starts from: a typed variable, or `Order` in `Order::where()->get()`.
fn chain_class(
    tokens: &[Token],
    start: usize,
    end: usize,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
) -> Option<String> {
    if let Some(class) = php_expression_class(tokens, start, end, scope, types) {
        return Some(class);
    }
    let (name, next) = parse_qualified_name(tokens, start);
    let is_static_call = !name.is_empty()
        && next + 2 < end
        && tokens[next].text == "::"
        && tokens[next + 2].text == "("
        && tokens[next + 1].text != "factory";
    is_static_call.then(|| scope.resolve(&name))?
}

/// String keys of array literals passed as arguments, including rows such as `[['a' => 1]]`.
fn array_keys(tokens: &[Token], open: usize) -> Vec<usize> {
    let close = find_matching_delim(
        tokens,
        open,
        &tokens[open].text,
        closing(&tokens[open].text),
    );
    let mut keys = Vec::new();
    for (start, end) in items(tokens, open, close) {
        if tokens[start].text == "[" {
            keys.extend(array_keys(tokens, start));
        } else if tokens[open].text == "["
            && arrow_in(tokens, start, end) == Some(start + 1)
            && tokens[start].kind == TokKind::Str
        {
            keys.push(start);
        }
    }
    keys
}

fn closing(open: &str) -> &'static str {
    if open == "(" { ")" } else { "]" }
}

fn link_body(
    tokens: &[Token],
    body: &PhpBody,
    scope: PhpScope<'_>,
    project: &Project,
    links: &mut Links<'_>,
) {
    let owner = &body.owner_key;
    if !body.is_test
        && let Some(class) = &body.class_fqn
    {
        link_form_request(tokens, body, class, scope, project, links);
        if project.extends(class, |parent| parent == "Illuminate\\Database\\Seeder") {
            link_accounts(tokens, body, links);
        }
    }
    link_expressions(
        tokens,
        body.start,
        body.end,
        owner,
        body.is_test,
        scope,
        &body.types,
        project,
        links,
    );
}

fn link_form_request(
    tokens: &[Token],
    body: &PhpBody,
    class: &str,
    scope: PhpScope<'_>,
    project: &Project,
    links: &mut Links<'_>,
) {
    let method = body.owner_key.rsplit("::").next().unwrap_or_default();
    if body.owner_key != format!("{class}::{method}") {
        return;
    }
    let Some(open) = (body.declared_from..body.start).find(|&k| tokens[k].text == "(") else {
        return;
    };
    for parameter in php_parameters(tokens, open, scope) {
        if let Some(request) = parameter.class
            && project.extends(&request, |p| {
                p == "Illuminate\\Foundation\\Http\\FormRequest"
            })
        {
            links.link(
                "validates",
                &body.owner_key,
                &request,
                tokens[open].start_line,
            );
        }
    }
}

fn link_accounts(tokens: &[Token], body: &PhpBody, links: &mut Links<'_>) {
    for idx in body.start..body.end.saturating_sub(2) {
        if literal(&tokens[idx]).as_deref() == Some("email")
            && tokens[idx + 1].text == "=>"
            && let Some(email) = literal(&tokens[idx + 2]).filter(|e| e.contains('@'))
        {
            let key = format!("account:{email}");
            links.node("account", &key, tokens[idx].start_line);
            links.link("seeds", &body.owner_key, &key, tokens[idx].start_line);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn link_expressions(
    tokens: &[Token],
    start: usize,
    end: usize,
    owner: &str,
    is_test: bool,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    project: &Project,
    links: &mut Links<'_>,
) {
    for idx in start..end {
        let token = &tokens[idx];
        let line = token.start_line;
        if token.kind == TokKind::Ident && is_function_call(tokens, idx) {
            let open = idx + 1;
            match token.text.as_str() {
                "abort" | "abort_if" | "abort_unless" => {
                    let position = usize::from(token.text != "abort");
                    if let Some(&(status, _)) = arguments(tokens, open).get(position)
                        && tokens[status].kind == TokKind::Number
                    {
                        let key = format!("http:{}", tokens[status].text);
                        links.node("http_status", &key, line);
                        links.link("can_fail_with", owner, &key, line);
                    }
                }
                "config" => {
                    if let Some(key) = literal_argument(tokens, open, 0) {
                        links.link("reads_config", owner, &format!("config_key:{key}"), line);
                    }
                }
                "view" => {
                    if let Some(view) = literal_argument(tokens, open, 0) {
                        links.link("renders", owner, &format!("view:{view}"), line);
                    }
                }
                "to_route" => {
                    link_route_name(tokens, open, owner, line, project, links);
                }
                "event" | "dispatch" | "dispatch_sync" => {
                    if let Some(&(from, to)) = arguments(tokens, open).first()
                        && let Some(class) = php_expression_class(tokens, from, to, scope, types)
                    {
                        let relation = if token.text == "event" {
                            "emits"
                        } else {
                            "dispatches"
                        };
                        links.link(relation, owner, &class, line);
                    }
                }
                _ => {}
            }
            continue;
        }

        let is_member = idx + 1 < end
            && matches!(token.text.as_str(), "->" | "::")
            && tokens[idx + 1].kind == TokKind::Ident;
        if !is_member {
            continue;
        }
        let member = &tokens[idx + 1];
        if tokens.get(idx + 2).is_some_and(|t| t.text == "(") {
            if token.text == "::" {
                link_static_call(
                    tokens, idx, start, owner, is_test, scope, types, project, links,
                );
            } else {
                link_method_call(
                    tokens, idx, start, owner, is_test, scope, types, project, links,
                );
            }
        } else if token.text == "->"
            && let Some(class) = php_expression_class(
                tokens,
                php_receiver_start(tokens, receiver_end(tokens, idx), start),
                receiver_end(tokens, idx),
                scope,
                types,
            )
            && let Some(column) = project.column(&class, &member.text)
        {
            let relation = if assigns(tokens, idx + 2, end) {
                "writes"
            } else {
                "reads"
            };
            links.link(relation, owner, &column, member.start_line);
        }
    }
}

/// The end of the receiver before `->`, leaving out the `?` of `?->`.
pub(super) fn receiver_end(tokens: &[Token], arrow: usize) -> usize {
    if arrow > 0 && tokens[arrow - 1].text == "?" {
        arrow - 1
    } else {
        arrow
    }
}

/// True for `=` and compound assignments such as `+=` and `??=`.
fn assigns(tokens: &[Token], idx: usize, end: usize) -> bool {
    let mut at = idx;
    while at < end && matches!(tokens[at].text.as_str(), "+" | "-" | "*" | "/" | "." | "?") {
        at += 1;
    }
    is_php_assignment(tokens, at, end)
}

fn link_route_name(
    tokens: &[Token],
    open: usize,
    owner: &str,
    line: usize,
    project: &Project,
    links: &mut Links<'_>,
) -> bool {
    let route = literal_argument(tokens, open, 0).and_then(|n| project.route_names.get(&n));
    if let Some(route) = route {
        links.link("navigates", owner, route, line);
    }
    route.is_some()
}

#[allow(clippy::too_many_arguments)]
fn link_static_call(
    tokens: &[Token],
    colons: usize,
    floor: usize,
    owner: &str,
    is_test: bool,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    project: &Project,
    links: &mut Links<'_>,
) {
    let method = &tokens[colons + 1];
    let open = colons + 2;
    let line = method.start_line;
    let start = name_start(tokens, colons, floor);
    let (name, _) = parse_qualified_name(tokens, start);
    let Some(class) = scope.resolve(&name) else {
        return;
    };
    if is_test && project.classes.contains(&class) {
        links.link("tests", owner, &class, line);
    }
    let first_class = || {
        let (from, to) = *arguments(tokens, open).first()?;
        php_expression_class(tokens, from, to, scope, types)
    };
    match (short_name(&class), method.text.as_str()) {
        ("Config", "get") => {
            if let Some(key) = literal_argument(tokens, open, 0) {
                links.link("reads_config", owner, &format!("config_key:{key}"), line);
            }
        }
        ("View", "make") => {
            if let Some(view) = literal_argument(tokens, open, 0) {
                links.link("renders", owner, &format!("view:{view}"), line);
            }
        }
        ("Redirect", "route") => {
            link_route_name(tokens, open, owner, line, project, links);
        }
        ("Event", "dispatch") => {
            if let Some(event) = first_class() {
                links.link("emits", owner, &event, line);
            }
        }
        ("Bus", "dispatch") => {
            if let Some(job) = first_class() {
                links.link("dispatches", owner, &job, line);
            }
        }
        ("Gate", ability) if ABILITY_METHODS.contains(&ability) => {
            link_ability(tokens, open, owner, line, scope, types, project, links);
        }
        _ => link_columns(tokens, &class, colons + 1, owner, project, links),
    }
}

#[allow(clippy::too_many_arguments)]
fn link_method_call(
    tokens: &[Token],
    arrow: usize,
    floor: usize,
    owner: &str,
    is_test: bool,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    project: &Project,
    links: &mut Links<'_>,
) {
    let method = &tokens[arrow + 1];
    let open = arrow + 2;
    let line = method.start_line;
    let name = method.text.as_str();
    let end = receiver_end(tokens, arrow);
    let start = php_receiver_start(tokens, end, floor);
    let receiver = &tokens[start..end];

    let redirects = receiver.first().is_some_and(|t| t.text == "redirect") && name == "route";
    let livewire_redirect = receiver.len() == 1 && receiver[0].text == "$this";
    if (redirects || (livewire_redirect && name == "redirectRoute"))
        && link_route_name(tokens, open, owner, line, project, links)
    {
        links.explain(owner, method);
    }

    if ABILITY_METHODS.contains(&name)
        && link_ability(tokens, open, owner, line, scope, types, project, links)
    {
        links.explain(owner, method);
    }

    if RELATION_METHODS.contains(&name)
        && livewire_redirect
        && let Some(class) = scope.class_fqn
        && project.extends(class, |parent| MODEL_ROOTS.contains(&parent))
        && let Some(&(from, to)) = arguments(tokens, open).first()
        && let Some(related) = class_constant(tokens, from, to, scope)
    {
        links.link("relates_to", class, &related, line);
    }

    if is_test && REQUEST_METHODS.contains(&name) {
        link_test_request(tokens, open, name, owner, line, project, links);
    }

    if let Some(class) = chain_class(tokens, start, end, scope, types) {
        link_columns(tokens, &class, arrow + 1, owner, project, links);
    }
}

/// Columns named in an Eloquent write or query call.
fn link_columns(
    tokens: &[Token],
    class: &str,
    method: usize,
    owner: &str,
    project: &Project,
    links: &mut Links<'_>,
) {
    let name = tokens[method].text.as_str();
    let relation = if WRITE_METHODS.contains(&name) {
        "writes"
    } else if READ_METHODS.contains(&name) {
        "reads"
    } else {
        return;
    };
    let open = method + 1;
    let mut names = array_keys(tokens, open);
    let first_is_column = relation == "reads" || matches!(name, "increment" | "decrement");
    if first_is_column
        && let Some(&(start, end)) = arguments(tokens, open).first()
        && end == start + 1
    {
        names.push(start);
    }
    for at in names {
        if let Some(column) = literal(&tokens[at]).and_then(|n| project.column(class, &n)) {
            links.link(relation, owner, &column, tokens[at].start_line);
        }
    }
}

/// Links `can('create', Order::class)` to the policy method that answers it.
#[allow(clippy::too_many_arguments)]
fn link_ability(
    tokens: &[Token],
    open: usize,
    owner: &str,
    line: usize,
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    project: &Project,
    links: &mut Links<'_>,
) -> bool {
    let parts = arguments(tokens, open);
    let method = ability_method(tokens, &parts, scope, types, project);
    if let Some(method) = &method {
        links.link("authorizes", owner, method, line);
    }
    method.is_some()
}

pub(super) fn ability_method(
    tokens: &[Token],
    parts: &[(usize, usize)],
    scope: PhpScope<'_>,
    types: &ReceiverTypes,
    project: &Project,
) -> Option<String> {
    let ability = parts
        .first()
        .filter(|(start, end)| *end == start + 1)
        .and_then(|(start, _)| literal(&tokens[*start]))?;
    let (mut start, mut end) = *parts.get(1)?;
    if tokens[start].text == "[" {
        let close = find_matching_delim(tokens, start, "[", "]");
        (start, end) = *items(tokens, start, close).first()?;
    }
    let model = class_constant(tokens, start, end, scope)
        .or_else(|| php_expression_class(tokens, start, end, scope, types))?;
    project.policy_method(&model, &ability)
}

fn link_test_request(
    tokens: &[Token],
    open: usize,
    method: &str,
    owner: &str,
    line: usize,
    project: &Project,
    links: &mut Links<'_>,
) {
    let Some(&(start, end)) = arguments(tokens, open).first() else {
        return;
    };
    let verb = method.trim_end_matches("Json").to_ascii_uppercase();
    let route =
        if tokens[start].text == "route" && tokens.get(start + 1).is_some_and(|t| t.text == "(") {
            literal_argument(tokens, start + 1, 0).and_then(|n| project.route_names.get(&n))
        } else if end == start + 1 {
            literal(&tokens[start])
                .and_then(|uri| project.route_addresses.get(&(verb, join_address("", &uri))))
        } else {
            None
        };
    if let Some(route) = route {
        links.link("tests", owner, route, line);
    }
}
