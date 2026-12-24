//! The Molly MCP server over stdio: `molly-core mcp`.
//!
//! This is a port of `src/Mcp/MollyServer.php` and the parts of `laravel/mcp` it runs on
//! (`Server::handle`, `JsonRpcRequest`, the method classes in `Server/Methods`, `ToolInvoker`
//! and `Response`). It serves newline-delimited JSON-RPC 2.0, one response line per request.
//!
//! # rmcp decision
//!
//! The official Rust SDK (`rmcp` 3.16.0, Apache-2.0) was evaluated and not adopted.
//!
//! - It does not resolve in this workspace without network access: `cargo build --offline` with
//!   `rmcp = "=3.16.0"` fails with "no matching package named `chrono` found", because the local
//!   registry cache holds `rmcp` but not every crate it needs. Adding it would also pull in an async
//!   runtime and `schemars` for a server that only reads a line and writes a line.
//! - Its handler layer fixes behavior this server must keep identical to PHP. A default `call_tool`
//!   answers an unknown tool with `method_not_found` (-32601), where Laravel MCP answers -32602
//!   `Tool [name] not found.`. Tool errors, `tools/list` cursors, `initialize` version negotiation
//!   (`2025-11-25`, `2025-06-18`, `2025-03-26`, else the first), and error `data` members are all
//!   Laravel MCP behavior that would need overriding method by method.
//! - The ticket's parity bar is the PHP bytes: key order inside `inputSchema`, `\/` in every
//!   string, `annotations` holding only the hints PHP sets (`readOnlyHint` or `destructiveHint`).
//!   A serde-struct SDK writes its own field order and omits PHP's. Writing the envelope by hand
//!   with [`crate::php_json`] makes those bytes the same by construction.
//!
//! The six tools, two resource templates and one prompt come from `php_catalog.json`, captured from
//! `MollyServer` itself, so `tools/list` is the PHP output rather than a re-description of it.

use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use crate::catalog::{self, Catalog};
use crate::php_json::{Slashes, encode, php_assoc};
use crate::validator::{Rule, Rules, validate};
use crate::{prompts, resources, tools};

/// Largest request line accepted, in bytes.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// `ProtocolVersion::initializeSupported()` in `laravel/mcp`.
const INITIALIZE_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const SERVER_VERSION: &str = "2026-07-28";
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";

pub const SERVER_NAME: &str = "Molly";
pub const DEFAULT_PAGE: usize = 15;
pub const MAX_PAGE: usize = 50;

/// Where the Rust server reads its data.
#[derive(Debug, Clone)]
pub struct MollyConfig {
    /// The Laravel application, PHP's `base_path()`. Holds `composer.lock`, `.molly/` and
    /// `resources/molly/seams`.
    pub workspace: PathBuf,
    /// The Molly package checkout that holds `resources/planning`, `resources/seams` and
    /// `resources/tuitor`, PHP's `dirname(__DIR__, 2)` from `src/`.
    pub package_root: PathBuf,
    /// The application's SQLite database (tasks, task threads, seam revisions). `None` reads no
    /// application records and every tool that needs one says so.
    pub database: Option<PathBuf>,
    /// The knowledge graph database, PHP's `config('molly.knowledge.database')`.
    pub knowledge: PathBuf,
    /// Tuitor's `packs` folder, PHP's `config('molly.tuitor.packs')`.
    pub tuitor_packs: Option<PathBuf>,
}

impl MollyConfig {
    /// The default package root: the checkout this binary was built from.
    pub fn default_package_root() -> PathBuf {
        let built_from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        built_from.canonicalize().unwrap_or(built_from)
    }
}

/// What a tool handler returns. The three shapes are the three ways the PHP tools answer.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    /// `Response::structured($data)`: JSON text content plus `structuredContent`.
    Structured(Value),
    /// `Response::error($message)`.
    Error(String),
    /// `Response::make(Response::error($message))->withStructuredContent($data)`.
    ErrorWithStructured(String, Value),
}

/// A JSON-RPC error, as `Laravel\Mcp\Exceptions\JsonRpcException`.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

fn error_line(id: Option<&Value>, error: &RpcError) -> Value {
    let mut body = Map::new();
    body.insert("code".into(), json!(error.code));
    body.insert("message".into(), json!(error.message));
    if let Some(data) = &error.data {
        body.insert("data".into(), data.clone());
    }
    let mut out = Map::new();
    out.insert("jsonrpc".into(), json!("2.0"));
    if let Some(id) = id.filter(|id| id.is_string() || id.is_i64() || id.is_u64()) {
        out.insert("id".into(), id.clone());
    }
    out.insert("error".into(), Value::Object(body));
    Value::Object(out)
}

fn result_line(id: &Value, result: Value) -> Value {
    // `JsonRpcResponse::result` turns an empty result array into an empty object.
    let result = match result {
        Value::Array(items) if items.is_empty() => json!({}),
        other => other,
    };
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// A PHP list is a JSON object with sequential keys; `array_is_list` on decoded JSON objects.
fn is_json_object(value: &Value) -> bool {
    match value {
        Value::Object(_) => true,
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// Handles one raw line. `None` when no response is owed (a valid notification).
pub fn handle_line(config: &MollyConfig, raw: &str) -> Option<String> {
    let response = handle(config, raw)?;
    Some(encode(&response, Slashes::Escaped))
}

fn handle(config: &MollyConfig, raw: &str) -> Option<Value> {
    let Ok(decoded) = serde_json::from_str::<Value>(raw) else {
        return Some(error_line(
            None,
            &RpcError::new(
                -32700,
                "Parse error: Invalid JSON was received by the server.",
            ),
        ));
    };
    let object = match &decoded {
        Value::Object(map) => map.clone(),
        Value::Array(items) if items.is_empty() => Map::new(),
        _ => {
            return Some(error_line(
                None,
                &RpcError::new(
                    -32600,
                    "Invalid Request: The request must be a JSON object.",
                ),
            ));
        }
    };

    let Some(id) = object.get("id") else {
        // A notification: only a malformed one is answered.
        return notification_error(&object).map(|error| error_line(None, &error));
    };
    match handle_request(config, &object, id) {
        Ok(result) => Some(result_line(id, result)),
        Err(error) => Some(error_line(Some(id), &error)),
    }
}

fn notification_error(object: &Map<String, Value>) -> Option<RpcError> {
    if object.get("jsonrpc") != Some(&json!("2.0")) {
        return Some(RpcError::new(
            -32600,
            "Invalid Request: Invalid JSON-RPC version. Must be \"2.0\".",
        ));
    }
    if !object.get("method").is_some_and(Value::is_string) {
        return Some(RpcError::new(
            -32600,
            "Invalid Request: Invalid or missing \"method\". Must be a string.",
        ));
    }
    match object.get("params") {
        None => None,
        Some(params) if is_json_object(params) => None,
        Some(_) => Some(RpcError::new(
            -32602,
            "Invalid params: The [params] member must be an object.",
        )),
    }
}

fn handle_request(
    config: &MollyConfig,
    object: &Map<String, Value>,
    id: &Value,
) -> Result<Value, RpcError> {
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return Err(RpcError::new(
            -32600,
            "Invalid Request: The [id] member must be a string, number.",
        ));
    }
    if object.get("jsonrpc") != Some(&json!("2.0")) {
        return Err(RpcError::new(
            -32600,
            "Invalid Request: The [jsonrpc] member must be exactly [2.0].",
        ));
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Err(RpcError::new(
            -32600,
            "Invalid Request: The [method] member is required and must be a string.",
        ));
    };
    let params = match object.get("params") {
        None => Value::Object(Map::new()),
        Some(params) if is_json_object(params) => match params {
            Value::Array(_) => Value::Object(Map::new()),
            other => other.clone(),
        },
        Some(_) => {
            return Err(RpcError::new(
                -32602,
                "Invalid params: The [params] member must be an object.",
            ));
        }
    };

    let meta = params.get("_meta").filter(|meta| is_json_object(meta));
    let meta_has = |key: &str| meta.is_some_and(|meta| meta.get(key).is_some());
    let legacy = !meta_has(META_VERSION) && !meta_has(META_CAPABILITIES);
    if !legacy {
        return Err(unserved_meta_request(meta));
    }

    const METHODS: [&str; 9] = [
        "tools/list",
        "tools/call",
        "resources/list",
        "resources/read",
        "resources/templates/list",
        "prompts/list",
        "prompts/get",
        "initialize",
        "ping",
    ];
    if !METHODS.contains(&method) {
        return Err(RpcError::new(
            -32601,
            format!("The method [{method}] was not found."),
        ));
    }
    if let Some(arguments) = params.get("arguments")
        && !is_json_object(arguments)
    {
        return Err(RpcError::new(
            -32602,
            "Invalid params: The [arguments] member must be an object.",
        ));
    }

    let catalog = catalog::catalog();
    match method {
        "initialize" => Ok(initialize(catalog, &params)),
        "ping" => Ok(json!({})),
        "tools/list" => list(&params, "tools", catalog.tool_entries()),
        "resources/list" => list(&params, "resources", Vec::new()),
        "resources/templates/list" => {
            list(&params, "resourceTemplates", catalog.template_entries())
        }
        "prompts/list" => list(&params, "prompts", catalog.prompt_entries()),
        "tools/call" => call_tool(config, catalog, &params, id),
        "resources/read" => read_resource(config, &params),
        "prompts/get" => get_prompt(config, &params),
        _ => unreachable!("every served method is matched above"),
    }
}

/// `Server::validateProtocolMeta` for a request that carries the 2026-07-28 `_meta` members.
/// The request format itself is not served: Molly's Rust server speaks the `initialize` handshake.
fn unserved_meta_request(meta: Option<&Value>) -> RpcError {
    let meta = meta.cloned().unwrap_or(Value::Null);
    for (key, valid) in [
        (
            META_VERSION,
            meta.get(META_VERSION).is_some_and(Value::is_string),
        ),
        (
            META_CAPABILITIES,
            meta.get(META_CAPABILITIES).is_some_and(is_json_object),
        ),
    ] {
        if !valid {
            return RpcError::new(
                -32602,
                format!(
                    "Invalid params: The request [_meta] is missing the required [{key}] member."
                ),
            );
        }
    }
    let requested = meta.get(META_VERSION).cloned().unwrap_or(Value::Null);
    if requested != json!(SERVER_VERSION) {
        return RpcError {
            code: -32022,
            message: "Unsupported protocol version".into(),
            data: Some(json!({"supported": [SERVER_VERSION], "requested": requested})),
        };
    }
    RpcError::new(
        -32601,
        "The Rust Molly server does not serve 2026-07-28 requests. Send initialize with protocolVersion 2025-06-18.",
    )
}

fn initialize(catalog: &Catalog, params: &Value) -> Value {
    let requested = params.get("protocolVersion").and_then(Value::as_str);
    let version = requested
        .filter(|version| INITIALIZE_VERSIONS.contains(version))
        .unwrap_or(INITIALIZE_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {
            "tools": {"listChanged": false},
            "resources": {"listChanged": false},
            "prompts": {"listChanged": false},
        },
        "serverInfo": {"name": SERVER_NAME, "version": "1.0.0"},
        "instructions": catalog.instructions(),
    })
}

fn param_rules() -> Rules {
    vec![
        ("cursor", vec![Rule::Sometimes, Rule::String]),
        (
            "per_page",
            vec![Rule::Sometimes, Rule::Integer, Rule::Min(1)],
        ),
    ]
}

/// The `cursor` and `per_page` checks of `ListTools` and its siblings. `nullable` lets null pass.
fn check_page_params(params: &Value) -> Result<(), RpcError> {
    let mut data = params.clone();
    if let Value::Object(map) = &mut data {
        map.retain(|key, value| !((key == "cursor" || key == "per_page") && value.is_null()));
    }
    let failures = validate(&data, &param_rules());
    // `integer:strict` accepts JSON integers only.
    let strict = params
        .get("per_page")
        .is_some_and(|value| !value.is_null() && !value.is_i64() && !value.is_u64());
    if failures.is_empty() && !strict {
        return Ok(());
    }
    let mut message = failures.joined();
    if strict && !failures.messages.iter().any(|(name, _)| name == "per_page") {
        message = "The per page field must be an integer.".to_owned();
    }
    Err(RpcError::new(-32602, message))
}

fn list(params: &Value, key: &str, items: Vec<Value>) -> Result<Value, RpcError> {
    check_page_params(params)?;
    let per_page = params
        .get("per_page")
        .and_then(Value::as_i64)
        .map_or(DEFAULT_PAGE, |value| value.max(0) as usize)
        .min(MAX_PAGE);
    let start = params
        .get("cursor")
        .and_then(Value::as_str)
        .and_then(decode_cursor)
        .unwrap_or(0);
    let total = items.len();
    let page: Vec<Value> = items.into_iter().skip(start).take(per_page).collect();
    let mut result = Map::new();
    result.insert(key.to_owned(), Value::Array(page));
    if total > start + per_page {
        result.insert("nextCursor".into(), json!(encode_cursor(start + per_page)));
    }
    Ok(Value::Object(result))
}

fn encode_cursor(offset: usize) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(format!("{{\"offset\":{offset}}}"))
}

fn decode_cursor(cursor: &str) -> Option<usize> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cursor)
        .ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    let offset = value.as_object()?.get("offset")?;
    let offset = match offset {
        Value::Number(number) => number.as_i64().unwrap_or(0),
        Value::String(text) => text.trim().parse::<i64>().unwrap_or(0),
        Value::Bool(true) => 1,
        _ => 0,
    };
    Some(offset.max(0) as usize)
}

fn name_rules() -> Rules {
    vec![("name", vec![Rule::Sometimes, Rule::String])]
}

fn call_tool(
    config: &MollyConfig,
    catalog: &Catalog,
    params: &Value,
    _id: &Value,
) -> Result<Value, RpcError> {
    let mut data = params.clone();
    if let Value::Object(map) = &mut data {
        map.retain(|key, value| !(key == "name" && value.is_null()));
    }
    let failures = validate(&data, &name_rules());
    if !failures.is_empty() {
        return Err(RpcError::new(-32602, failures.joined()));
    }
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err(RpcError::new(-32602, "Missing [name] parameter."));
    };
    if !catalog.has_tool(name) {
        return Err(RpcError::new(-32602, format!("Tool [{name}] not found.")));
    }
    let arguments = params
        .get("arguments")
        .map(|arguments| match arguments {
            Value::Array(_) => Value::Object(Map::new()),
            other => other.clone(),
        })
        .unwrap_or_else(|| Value::Object(Map::new()));
    let outcome = tools::call(config, name, &arguments);
    Ok(tool_result(outcome))
}

/// `ToolInvoker::serializable`: `content`, `isError`, then `structuredContent` when set.
pub fn tool_result(outcome: ToolOutcome) -> Value {
    match outcome {
        ToolOutcome::Structured(data) => {
            let data = php_assoc(&data);
            let text = encode(&data, Slashes::Plain);
            json!({
                "content": [{"type": "text", "text": text}],
                "isError": false,
                "structuredContent": data,
            })
        }
        ToolOutcome::Error(message) => json!({
            "content": [{"type": "text", "text": message}],
            "isError": true,
        }),
        ToolOutcome::ErrorWithStructured(message, data) => json!({
            "content": [{"type": "text", "text": message}],
            "isError": true,
            "structuredContent": php_assoc(&data),
        }),
    }
}

fn read_resource(config: &MollyConfig, params: &Value) -> Result<Value, RpcError> {
    let mut data = params.clone();
    if let Value::Object(map) = &mut data {
        map.retain(|key, value| !(key == "uri" && value.is_null()));
    }
    let failures = validate(&data, &vec![("uri", vec![Rule::Sometimes, Rule::String])]);
    if !failures.is_empty() {
        return Err(RpcError::new(-32602, failures.joined()));
    }
    let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
    if uri.is_empty() || uri == "0" {
        return Err(RpcError::new(-32602, "Missing [uri] parameter."));
    }
    let Some(resource) = resources::resolve(uri) else {
        return Err(RpcError {
            code: -32602,
            message: format!("Resource [{uri}] not found."),
            data: Some(json!({"uri": uri})),
        });
    };
    match resources::read(config, &resource) {
        Ok(contents) => Ok(json!({"contents": [contents]})),
        Err(message) => Err(RpcError::new(-32603, message)),
    }
}

fn get_prompt(config: &MollyConfig, params: &Value) -> Result<Value, RpcError> {
    let mut data = params.clone();
    if let Value::Object(map) = &mut data {
        map.retain(|key, value| !(key == "name" && value.is_null()));
    }
    let failures = validate(&data, &name_rules());
    if !failures.is_empty() {
        return Err(RpcError::new(-32602, failures.joined()));
    }
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() || name == "0" {
        return Err(RpcError::new(-32602, "Missing [name] parameter."));
    }
    if !prompts::exists(name) {
        return Err(RpcError::new(-32602, format!("Prompt [{name}] not found.")));
    }
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    match prompts::get(config, name, &arguments) {
        Ok(text) => Ok(json!({
            "description": prompts::description(name),
            "messages": [{"role": "user", "content": {"type": "text", "text": text}}],
        })),
        Err(message) => Err(RpcError::new(-32603, message)),
    }
}

/// Reads one line (without the newline) into `line`, keeping at most `limit + 1` bytes and
/// draining the rest of an oversized line. Returns the number of bytes read, 0 at end of input.
fn read_line_bounded(
    input: &mut impl BufRead,
    line: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<usize> {
    let mut total = 0;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let chunk_len = newline.unwrap_or(available.len());
        if line.len() <= limit {
            let keep = chunk_len.min(limit + 1 - line.len());
            line.extend_from_slice(&available[..keep]);
        }
        total += chunk_len;
        let consumed = newline.map_or(chunk_len, |index| index + 1);
        input.consume(consumed);
        if newline.is_some() {
            return Ok(total.max(1));
        }
    }
}

/// Serves stdio until end of input and returns the exit code.
pub fn serve(config: &MollyConfig) -> std::io::Result<i32> {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    serve_streams(config, &mut input, &mut output)
}

pub fn serve_streams(
    config: &MollyConfig,
    input: &mut impl BufRead,
    output: &mut impl Write,
) -> std::io::Result<i32> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        line.clear();
        if read_line_bounded(input, &mut line, MAX_LINE_BYTES)? == 0 {
            return Ok(0);
        }
        let response = if line.len() > MAX_LINE_BYTES {
            Some(encode(
                &error_line(
                    None,
                    &RpcError::new(-32600, "Invalid Request: message too large."),
                ),
                Slashes::Escaped,
            ))
        } else {
            match std::str::from_utf8(&line) {
                Ok(text) => handle_line(config, text.trim_end_matches('\r')),
                Err(_) => Some(encode(
                    &error_line(
                        None,
                        &RpcError::new(
                            -32700,
                            "Parse error: Invalid JSON was received by the server.",
                        ),
                    ),
                    Slashes::Escaped,
                )),
            }
        };
        if let Some(response) = response {
            output.write_all(response.as_bytes())?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> MollyConfig {
        MollyConfig {
            workspace: PathBuf::from("/nonexistent/workspace"),
            package_root: MollyConfig::default_package_root(),
            database: None,
            knowledge: PathBuf::from("/nonexistent/knowledge.sqlite"),
            tuitor_packs: None,
        }
    }

    fn reply(line: &str) -> Value {
        serde_json::from_str(&handle_line(&config(), line).expect("a reply")).expect("json")
    }

    #[test]
    fn notifications_get_no_reply_and_bad_json_gets_a_parse_error() {
        assert_eq!(
            handle_line(
                &config(),
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            ),
            None
        );
        let parse = reply("{nope");
        assert_eq!(parse["error"]["code"], -32700);
        assert!(parse.get("id").is_none());
    }

    #[test]
    fn cursors_round_trip_the_php_shape() {
        assert_eq!(encode_cursor(2), "eyJvZmZzZXQiOjJ9");
        assert_eq!(decode_cursor("eyJvZmZzZXQiOjJ9"), Some(2));
        assert_eq!(decode_cursor("not base64!"), None);
    }

    #[test]
    fn paginates_with_a_next_cursor() {
        let page = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"resources/templates/list","params":{"per_page":1}}"#,
        );
        assert_eq!(
            page["result"]["resourceTemplates"].as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(page["result"]["nextCursor"], "eyJvZmZzZXQiOjF9");
    }

    #[test]
    fn tool_results_follow_the_laravel_mcp_shape() {
        let structured = tool_result(ToolOutcome::Structured(json!({"a": "x/y", "b": {}})));
        assert_eq!(structured["content"][0]["text"], r#"{"a":"x/y","b":[]}"#);
        assert_eq!(structured["isError"], false);
        assert_eq!(
            structured["structuredContent"],
            json!({"a": "x/y", "b": []})
        );

        let failed = tool_result(ToolOutcome::Error("nope".into()));
        assert_eq!(
            failed,
            json!({"content": [{"type": "text", "text": "nope"}], "isError": true})
        );

        let both = tool_result(ToolOutcome::ErrorWithStructured(
            "nope".into(),
            json!({"error": {"code": "X"}}),
        ));
        assert_eq!(both["structuredContent"]["error"]["code"], "X");
    }

    #[test]
    fn unserved_tools_are_not_found() {
        let reply = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"molly_task"}}"#,
        );
        assert_eq!(
            reply["error"],
            json!({"code": -32602, "message": "Tool [molly_task] not found."})
        );
    }
}
