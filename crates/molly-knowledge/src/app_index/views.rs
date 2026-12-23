//! Links that start or end in a Blade view: what renders it, the classes of the variables it
//! receives, the columns it reads, and the Livewire methods its controls call.

use std::collections::{BTreeMap, BTreeSet};

use super::blade::{self, Template};
use super::laravel::{
    Links, Project, SourceFile, ability_method, arguments, camel, class_line, is_function_call,
    keyed_entries, link_expressions, literal, literal_argument, scope_of, short_name,
};
use super::{
    FileExtraction, PhpBody, PhpScope, ReceiverTypes, SourceSpan, Token, is_ident_cont,
    php_expression_class, php_expression_end, php_part, php_property_types,
};

/// Variable classes a view receives. `None` marks a name whose sources disagree.
type ViewData = BTreeMap<String, Option<String>>;

struct ViewUse {
    view: String,
    data: ViewData,
    /// The Livewire component that renders the view, when one does.
    component: Option<String>,
}

pub(super) fn link_views(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &Project,
    links: &mut [Links<'_>],
) {
    let mut templates: BTreeMap<&str, Template> = BTreeMap::new();
    for (view, index) in &project.views {
        let source = files[*index].source;
        let key = format!("view:{view}");
        let lines = source.lines().count().max(1);
        links[*index].declare("view", &key, 1);
        if let Some(symbol) = links[*index].symbols.last_mut() {
            symbol.content = source.to_string();
            symbol.span = SourceSpan {
                start_line: 1,
                end_line: lines,
                start_byte: 0,
                end_byte: source.len(),
            };
        }
        templates.insert(
            view,
            blade::parse(source, php_part(files[*index].path, source).len()),
        );
    }

    let mut data: BTreeMap<String, ViewData> = BTreeMap::new();
    let mut components: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for used in view_uses(files, extracted, project, links) {
        merge_view_data(data.entry(used.view.clone()).or_default(), used.data);
        if let Some(component) = used.component {
            components.entry(used.view).or_default().insert(component);
        }
    }
    // Attributes pass classes from a view to its components, so repeat until nothing is added.
    loop {
        let mut changed = false;
        for (view, template) in &templates {
            let known = view_types(data.get(*view));
            for (child, passed) in component_data(template, &known, project) {
                changed |= merge_view_data(data.entry(child).or_default(), passed);
            }
        }
        if !changed {
            break;
        }
    }

    for (view, template) in &templates {
        let index = project.views[*view];
        link_template(
            view,
            template,
            &view_types(data.get(*view)),
            components.get(*view),
            project,
            &mut links[index],
        );
    }
}

fn merge_view_data(known: &mut ViewData, added: ViewData) -> bool {
    let mut changed = false;
    for (name, class) in added {
        match known.get(&name) {
            None => {
                known.insert(name, class);
                changed = true;
            }
            Some(Some(current)) if Some(current) != class.as_ref() => {
                known.insert(name, None);
                changed = true;
            }
            Some(_) => {}
        }
    }
    changed
}

fn view_types(data: Option<&ViewData>) -> ReceiverTypes {
    ReceiverTypes {
        variables: data.cloned().unwrap_or_default(),
        ..ReceiverTypes::default()
    }
}

/// Every `view('name', [...])` in PHP, with the classes of the data it passes.
fn view_uses(
    files: &[SourceFile<'_>],
    extracted: &[&FileExtraction],
    project: &Project,
    links: &mut [Links<'_>],
) -> Vec<ViewUse> {
    let mut uses = Vec::new();
    for (index, (file, extraction)) in files.iter().zip(extracted).enumerate() {
        let tokens = &file.tokens;
        for body in &extraction.bodies {
            let scope = scope_of(extraction, body.class_fqn.as_deref());
            let component = body
                .class_fqn
                .as_deref()
                .filter(|class| is_livewire(project, class));
            for idx in body.start..body.end {
                if tokens[idx].text != "view" || !is_function_call(tokens, idx) {
                    continue;
                }
                let Some(view) = literal_argument(tokens, idx + 1, 0) else {
                    continue;
                };
                let mut data = component.map_or_else(ViewData::new, |_| public_data(body));
                if let Some(&(start, _)) = arguments(tokens, idx + 1).get(1) {
                    if tokens[start].text == "[" {
                        for (key, from, to) in keyed_entries(tokens, start) {
                            if let Some(name) = literal(&tokens[key]) {
                                let class =
                                    php_expression_class(tokens, from, to, scope, &body.types);
                                data.insert(format!("${name}"), class);
                            }
                        }
                    } else if tokens[start].text == "compact" {
                        for (from, _) in arguments(tokens, start + 1) {
                            if let Some(name) = literal(&tokens[from]) {
                                let variable = format!("${name}");
                                let class = body.types.variables.get(&variable).cloned().flatten();
                                data.insert(variable, class);
                            }
                        }
                    }
                }
                uses.push(ViewUse {
                    view,
                    data,
                    component: component.map(str::to_string),
                });
            }
        }

        // Livewire renders the view named after the class when there is no `render` method.
        for class in &extraction.classes {
            let alias = project.components.iter().find(|(_, c)| **c == class.fqn);
            let Some((alias, _)) = alias.filter(|_| is_livewire(project, &class.fqn)) else {
                continue;
            };
            let view = format!("livewire.{alias}");
            if project.methods.contains(&format!("{}::render", class.fqn))
                || !project.views.contains_key(&view)
            {
                continue;
            }
            let line = class_line(extraction, &class.fqn);
            links[index].link("renders", &class.fqn, &format!("view:{view}"), line);
            uses.push(ViewUse {
                view,
                data: class_properties(tokens, class.start, class.end, scope_of(extraction, None)),
                component: Some(class.fqn.clone()),
            });
        }
    }
    uses
}

fn is_livewire(project: &Project, class: &str) -> bool {
    project.extends(class, |parent| parent == "Livewire\\Component")
}

fn public_data(body: &PhpBody) -> ViewData {
    body.types
        .properties
        .iter()
        .map(|(name, class)| (format!("${name}"), Some(class.clone())))
        .collect()
}

fn class_properties(tokens: &[Token], start: usize, end: usize, scope: PhpScope<'_>) -> ViewData {
    php_property_types(tokens, start, end, scope)
        .into_iter()
        .map(|(name, class)| (format!("${name}"), Some(class)))
        .collect()
}

/// Classes each `<x-name>` component receives through its bound attributes.
fn component_data(
    template: &Template,
    types: &ReceiverTypes,
    project: &Project,
) -> Vec<(String, ViewData)> {
    let scope_imports = BTreeMap::new();
    let scope = view_scope(&scope_imports);
    let mut found = Vec::new();
    for tag in &template.tags {
        let Some(view) = tag
            .name
            .strip_prefix("x-")
            .and_then(|name| project.component_view(name))
        else {
            continue;
        };
        let mut data = ViewData::new();
        for attribute in &tag.attributes {
            let Some(name) = attribute.name.strip_prefix(':') else {
                continue;
            };
            if name.starts_with(':') {
                continue;
            }
            // `:$order` is short for `:order="$order"`.
            let value = if attribute.value.is_empty() {
                name
            } else {
                &attribute.value
            };
            let tokens = blade::expression(value, attribute.line);
            let class = php_expression_class(&tokens, 0, tokens.len(), scope, types);
            data.insert(format!("${}", camel(name.trim_start_matches('$'))), class);
        }
        found.push((view, data));
    }
    found
}

fn view_scope(imports: &BTreeMap<String, String>) -> PhpScope<'_> {
    PhpScope {
        class_fqn: None,
        current_ns: "",
        imports,
    }
}

fn link_template(
    view: &str,
    template: &Template,
    types: &ReceiverTypes,
    components: Option<&BTreeSet<String>>,
    project: &Project,
    links: &mut Links<'_>,
) {
    let owner = format!("view:{view}");
    let mut imports = BTreeMap::new();
    for directive in template.directives.iter().filter(|d| d.name == "use") {
        if let Some(class) = directive.arguments.first().and_then(literal) {
            let class = class.trim_start_matches('\\').to_string();
            imports.insert(short_name(&class).to_string(), class);
        }
    }
    let scope = view_scope(&imports);

    for tokens in template
        .expressions
        .iter()
        .chain(template.directives.iter().map(|d| &d.arguments))
    {
        link_expressions(
            tokens,
            0,
            tokens.len(),
            &owner,
            false,
            scope,
            types,
            project,
            links,
        );
    }

    for directive in &template.directives {
        let tokens = &directive.arguments;
        let name = tokens.first().and_then(literal);
        match directive.name.as_str() {
            "can" | "cannot" | "elsecan" | "elsecannot" => {
                let parts = items_of(tokens);
                if let Some(method) = ability_method(tokens, &parts, scope, types, project) {
                    links.link("authorizes", &owner, &method, directive.line);
                }
            }
            "include" | "extends" | "component" | "includeIf" => {
                if let Some(name) = name {
                    links.link("renders", &owner, &format!("view:{name}"), directive.line);
                }
            }
            "livewire" => {
                if let Some(class) = name.and_then(|n| project.components.get(&n)) {
                    links.link("renders", &owner, class, directive.line);
                }
            }
            _ => {}
        }
    }

    for tag in &template.tags {
        if let Some(name) = tag.name.strip_prefix("x-") {
            if name != "slot" && !name.starts_with("slot:") {
                let target = project
                    .component_view(name)
                    .map_or_else(|| tag.name.clone(), |child| format!("view:{child}"));
                links.link("renders", &owner, &target, tag.line);
            }
        } else if let Some(class) = tag
            .name
            .strip_prefix("livewire:")
            .and_then(|name| project.components.get(name))
        {
            links.link("renders", &owner, class, tag.line);
        }
        link_control(tag, view, &owner, components, project, links);
    }
}

/// Argument ranges when the tokens are already the inside of the parentheses.
fn items_of(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut start = 0;
    while start < tokens.len() {
        let end = php_expression_end(tokens, start, tokens.len());
        found.push((start, end));
        start = end + 1;
    }
    found
}

fn link_control(
    tag: &blade::Tag,
    view: &str,
    owner: &str,
    components: Option<&BTreeSet<String>>,
    project: &Project,
    links: &mut Links<'_>,
) {
    let actions: Vec<(&str, &str)> = tag
        .attributes
        .iter()
        .filter_map(|a| Some((a.name.as_str(), livewire_action(&a.name, &a.value)?)))
        .collect();
    let test_id = tag
        .attribute("data-testid")
        .or_else(|| tag.attribute("dusk"));
    let is_field = matches!(
        tag.name.as_str(),
        "a" | "button" | "input" | "select" | "textarea"
    );
    if actions.is_empty() && !(is_field && test_id.is_some()) {
        return;
    }
    let id = test_id
        .or_else(|| tag.attribute("id"))
        .map(str::to_string)
        .or_else(|| {
            actions
                .first()
                .map(|(name, method)| format!("{name}={method}"))
        })
        .unwrap_or_default();
    let key = format!("control:{view}#{id}");
    links.node("control", &key, tag.line);
    links.link("has_control", owner, &key, tag.line);
    for (_, method) in actions {
        for component in components.into_iter().flatten() {
            let target = format!("{component}::{method}");
            if project.methods.contains(&target) {
                links.link("triggers", &key, &target, tag.line);
            }
        }
    }
}

/// The method name in `wire:click="cancel(1)"`. Magic actions such as `$refresh` name no method.
fn livewire_action<'a>(attribute: &str, value: &'a str) -> Option<&'a str> {
    let event = attribute.strip_prefix("wire:")?.split('.').next()?;
    if matches!(
        event,
        "model"
            | "key"
            | "loading"
            | "target"
            | "dirty"
            | "navigate"
            | "ignore"
            | "id"
            | "poll"
            | "init"
            | "offline"
            | "transition"
            | "stream"
            | "confirm"
            | "current"
            | "cloak"
            | "replace"
            | "show"
            | "text"
            | "snapshot"
            | "effects"
    ) {
        return None;
    }
    let name = value.trim().split('(').next().unwrap_or_default().trim();
    let is_method = !name.is_empty() && name.bytes().all(is_ident_cont);
    is_method.then_some(name)
}
