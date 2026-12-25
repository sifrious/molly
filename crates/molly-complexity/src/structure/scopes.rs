//! `Scopes.php`: every class-like body and every function with a body, in source order,
//! named as PHP's `Scopes::all()` names them.

use std::collections::HashMap;

use super::lexer::{self, Kind};
use super::stream::{Failure, TokenStream};

const READING: &str = "reading a declaration";

const AMPERSAND: [Kind; 2] = [
    lexer::T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG,
    lexer::T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Class,
    Function,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunctionKind {
    Function,
    Method,
    Closure,
    ArrowFunction,
}

impl FunctionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FunctionKind::Function => "function",
            FunctionKind::Method => "method",
            FunctionKind::Closure => "closure",
            FunctionKind::ArrowFunction => "arrow_function",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub kind: ScopeKind,
    pub keyword: usize,
    pub open: usize,
    pub close: usize,
    pub symbol: String,
    pub function: Option<FunctionKind>,
}

struct Found {
    kind: ScopeKind,
    keyword: usize,
    open: usize,
    close: usize,
    name: Option<String>,
    arrow: bool,
    namespace: String,
}

pub fn all(stream: &TokenStream<'_>) -> Result<Vec<Scope>, Failure> {
    let mut named: Vec<Scope> = Vec::new();
    let mut enclosing: Vec<Scope> = Vec::new();
    let mut ordinals: HashMap<String, usize> = HashMap::new();
    let mut seen: HashMap<String, usize> = HashMap::new();

    for found in find(stream)? {
        while enclosing
            .last()
            .is_some_and(|scope| scope.close < found.keyword)
        {
            enclosing.pop();
        }
        let mut scope = name(&found, enclosing.last(), &mut ordinals);
        let count = seen.entry(scope.symbol.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            scope.symbol = format!("{}#{}", scope.symbol, count);
        }
        named.push(scope.clone());
        enclosing.push(scope);
    }

    Ok(named)
}

fn text(stream: &TokenStream<'_>, index: usize) -> String {
    String::from_utf8_lossy(stream.text(index)).into_owned()
}

fn find(stream: &TokenStream<'_>) -> Result<Vec<Found>, Failure> {
    let mut scopes = Vec::new();
    let mut namespace = String::new();
    let mut namespace_end = usize::MAX;

    let mut index = 0;
    while index < stream.count() {
        if index > namespace_end {
            namespace = String::new();
            namespace_end = usize::MAX;
        }
        if stream.is(index, &[lexer::T_NAMESPACE]) {
            (namespace, namespace_end) = namespace_at(stream, index)?;
            index += 1;
            continue;
        }

        let found = if stream.is(
            index,
            &[
                lexer::T_CLASS,
                lexer::T_INTERFACE,
                lexer::T_TRAIT,
                lexer::T_ENUM,
            ],
        ) {
            Some(class_at(stream, index)?)
        } else if stream.is(index, &[lexer::T_FUNCTION]) {
            function_at(stream, index)?
        } else if stream.is(index, &[lexer::T_FN]) {
            Some(arrow_at(stream, index)?)
        } else {
            None
        };
        if let Some(mut found) = found {
            found.namespace = namespace.clone();
            scopes.push(found);
        }
        index += 1;
    }

    Ok(scopes)
}

fn name(found: &Found, parent: Option<&Scope>, ordinals: &mut HashMap<String, usize>) -> Scope {
    let owner = parent.map_or("{main}".to_owned(), |parent| parent.symbol.clone());
    let plain = found.name.clone().unwrap_or_default();
    let qualified = if found.namespace.is_empty() {
        plain.clone()
    } else {
        format!("{}\\{}", found.namespace, plain)
    };
    let mut next = |kind: &str| -> usize {
        let counter = ordinals.entry(format!("{owner} {kind}")).or_insert(0);
        *counter += 1;
        *counter
    };

    let (symbol, function) = if found.kind == ScopeKind::Class && found.name.is_some() {
        (qualified, None)
    } else if found.kind == ScopeKind::Class {
        (
            format!("{owner}{{class@anonymous#{}}}", next("class")),
            None,
        )
    } else if found.arrow {
        (
            format!("{owner}{{closure#{}}}", next("closure")),
            Some(FunctionKind::ArrowFunction),
        )
    } else if found.name.is_none() {
        (
            format!("{owner}{{closure#{}}}", next("closure")),
            Some(FunctionKind::Closure),
        )
    } else if parent.is_some_and(|parent| parent.kind == ScopeKind::Class) {
        (format!("{owner}::{plain}"), Some(FunctionKind::Method))
    } else {
        (qualified, Some(FunctionKind::Function))
    };

    Scope {
        kind: found.kind,
        keyword: found.keyword,
        open: found.open,
        close: found.close,
        symbol,
        function,
    }
}

fn namespace_at(stream: &TokenStream<'_>, index: usize) -> Result<(String, usize), Failure> {
    let mut name = String::new();
    for next in index + 1..stream.count() {
        if stream.is_char(next, b'{') {
            return Ok((name, stream.require_closer(next, READING)?));
        }
        if stream.is(next, &[Kind::Char(b';'), lexer::T_CLOSE_TAG]) {
            break;
        }
        name.push_str(&text(stream, next));
    }

    Ok((name, usize::MAX))
}

fn class_at(stream: &TokenStream<'_>, index: usize) -> Result<Found, Failure> {
    let name = stream
        .is(index + 1, &[lexer::T_STRING])
        .then(|| text(stream, index + 1));
    let mut open = index + 1;
    while open < stream.count() && !stream.is_char(open, b'{') {
        open = stream.closer(open).unwrap_or(open) + 1;
    }

    Ok(Found {
        kind: ScopeKind::Class,
        keyword: index,
        open,
        close: stream.require_closer(open, READING)?,
        name,
        arrow: false,
        namespace: String::new(),
    })
}

fn function_at(stream: &TokenStream<'_>, index: usize) -> Result<Option<Found>, Failure> {
    let mut next = if stream.is(index + 1, &AMPERSAND) {
        index + 2
    } else {
        index + 1
    };
    let name = stream
        .is(next, &[lexer::T_STRING])
        .then(|| text(stream, next));
    if name.is_some() {
        next += 1;
    }
    if !stream.is_char(next, b'(') {
        return Ok(None);
    }
    next = stream.after_parentheses(next, READING)?;
    if stream.is(next, &[lexer::T_USE]) {
        next = stream.after_parentheses(next + 1, READING)?;
    }
    next = after_return_type(stream, next, &[Kind::Char(b'{'), Kind::Char(b';')]);

    if stream.is_char(next, b';') {
        return Ok(None);
    }

    Ok(Some(Found {
        kind: ScopeKind::Function,
        keyword: index,
        open: next,
        close: stream.require_closer(next, READING)?,
        name,
        arrow: false,
        namespace: String::new(),
    }))
}

fn arrow_at(stream: &TokenStream<'_>, index: usize) -> Result<Found, Failure> {
    let next = if stream.is(index + 1, &AMPERSAND) {
        index + 2
    } else {
        index + 1
    };
    let next = after_return_type(
        stream,
        stream.after_parentheses(next, READING)?,
        &[lexer::T_DOUBLE_ARROW],
    );
    if !stream.is(next, &[lexer::T_DOUBLE_ARROW]) {
        return Err(stream.unexpected(next, READING));
    }

    Ok(Found {
        kind: ScopeKind::Function,
        keyword: index,
        open: next,
        close: arrow_end(stream, next + 1)?,
        name: None,
        arrow: true,
        namespace: String::new(),
    })
}

/// The last token of an arrow function's expression.
fn arrow_end(stream: &TokenStream<'_>, mut index: usize) -> Result<usize, Failure> {
    let mut ternaries = 0;
    while index < stream.count() {
        if stream.is(index, &[lexer::T_FN]) {
            index = arrow_at(stream, index)?.close;
        } else if stream.is(index, &[lexer::T_FUNCTION]) {
            index = function_at(stream, index)?
                .ok_or_else(|| stream.unexpected(index, READING))?
                .close;
        } else if let Some(closer) = stream.closer(index) {
            index = closer;
        } else if stream.is_char(index, b'?') {
            ternaries += 1;
        } else if stream.is_char(index, b':') && ternaries > 0 {
            ternaries -= 1;
        } else if stream.is(
            index,
            &[
                Kind::Char(b';'),
                Kind::Char(b','),
                Kind::Char(b')'),
                Kind::Char(b']'),
                Kind::Char(b'}'),
                Kind::Char(b':'),
                lexer::T_AS,
                lexer::T_CLOSE_TAG,
            ],
        ) {
            break;
        }
        index += 1;
    }

    // PHP returns $index - 1; an arrow function always has at least one token before its end.
    Ok(index.saturating_sub(1))
}

fn after_return_type(stream: &TokenStream<'_>, index: usize, stops: &[Kind]) -> usize {
    if !stream.is_char(index, b':') {
        return index;
    }

    let mut index = index + 1;
    while index < stream.count() && !stream.is(index, stops) {
        index = stream.closer(index).unwrap_or(index) + 1;
    }

    index
}
