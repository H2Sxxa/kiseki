//! JSON-RPC 2.0 / Model Context Protocol (MCP) dispatcher for `kiseki-mcp`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::guides::{all_guides, find_guide};
use crate::inspect::{
    inspect_spell_simulation, list_workspace_assets, validate_dmk_source, validate_world_source,
};
use crate::studio_client::{get_json, post_json, studio_bridge_addr};

const PROTOCOL_VERSION: &str = "2025-03-26";
const TOOLS_SCHEMA_JSON: &str = include_str!("../schemas/tools.json");
const PROMPTS_SCHEMA_JSON: &str = include_str!("../schemas/prompts.json");

static TOOLS_SCHEMA: OnceLock<Value> = OnceLock::new();
static PROMPTS_SCHEMA: OnceLock<Value> = OnceLock::new();

/// Incoming JSON-RPC 2.0 request or notification.
#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

/// Outgoing JSON-RPC 2.0 response.
#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// Stateful-free MCP server handling Kiseki guides, validation, simulation inspection,
/// and live Kiseki Studio control over stdio JSON-RPC 2.0.
#[derive(Clone, Debug)]
pub struct McpServer {
    studio_addr: String,
}

impl Default for McpServer {
    fn default() -> Self {
        Self::new()
    }
}

impl McpServer {
    /// Creates an MCP server using `KISEKI_STUDIO_BRIDGE_ADDR` or the default loopback port.
    pub fn new() -> Self {
        Self {
            studio_addr: studio_bridge_addr(),
        }
    }

    /// Creates an MCP server targeting an explicit Studio bridge `host:port`.
    pub fn with_studio_addr(studio_addr: impl Into<String>) -> Self {
        Self {
            studio_addr: studio_addr.into(),
        }
    }

    /// Processes a single JSON-RPC line and returns an optional JSON response line.
    ///
    /// Notifications (no `id`) return `None`.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(req) => req,
            Err(err) => {
                let resp = JsonRpcResponse::err(Value::Null, -32700, format!("parse error: {err}"));
                return serde_json::to_string(&resp).ok();
            }
        };

        let id = req.id?;
        let resp = match self.dispatch(&req.method, &req.params) {
            Ok(result) => JsonRpcResponse::ok(id, result),
            Err((code, msg)) => JsonRpcResponse::err(id, code, msg),
        };
        serde_json::to_string(&resp).ok()
    }

    fn dispatch(&self, method: &str, params: &Value) -> Result<Value, (i32, String)> {
        match method {
            "initialize" => Ok(handle_initialize()),
            "ping" => Ok(json!({})),
            "resources/list" => Ok(handle_resources_list()),
            "resources/read" => handle_resources_read(params),
            "prompts/list" => Ok(handle_prompts_list()),
            "prompts/get" => handle_prompts_get(params),
            "tools/list" => Ok(handle_tools_list()),
            "tools/call" => self.handle_tools_call(params),
            other => Err((-32601, format!("method not found: {other}"))),
        }
    }

    fn handle_tools_call(&self, params: &Value) -> Result<Value, (i32, String)> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| (-32602, "missing tool 'name'".to_owned()))?;
        let args = params.get("arguments").unwrap_or(&Value::Null);

        let outcome: Result<String, String> = match name {
            "get_guide" => tool_get_guide(args),
            "validate_dmk" => tool_validate_dmk(args),
            "validate_world" => tool_validate_world(args),
            "inspect_spell" => tool_inspect_spell(args),
            "list_workspace_assets" => tool_list_workspace_assets(args),
            "studio_status" => self.tool_studio_status(),
            "studio_open_scene" => self.tool_studio_open_scene(args),
            "studio_control" => self.tool_studio_control(args),
            unknown => return Err((-32602, format!("unknown tool: '{unknown}'"))),
        };

        match outcome {
            Ok(text) => Ok(tool_text_result(text, false)),
            Err(err) => Ok(tool_text_result(err, true)),
        }
    }

    fn tool_studio_status(&self) -> Result<String, String> {
        let val = get_json(&self.studio_addr, "/v1/status")?;
        pretty_json(&val)
    }

    fn tool_studio_open_scene(&self, args: &Value) -> Result<String, String> {
        let val = post_json(&self.studio_addr, "/v1/open", args)?;
        pretty_json(&val)
    }

    fn tool_studio_control(&self, args: &Value) -> Result<String, String> {
        let val = post_json(&self.studio_addr, "/v1/control", args)?;
        pretty_json(&val)
    }
}

fn handle_initialize() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {
            "resources": {},
            "prompts": {},
            "tools": {}
        },
        "serverInfo": {
            "name": "kiseki-mcp",
            "version": env!("CARGO_PKG_VERSION")
        },
        "instructions": "Kiseki MCP Server provides authoritative guides for authoring .dmk spell cards, danmaku shapes/triggers, .world scenarios, and WGSL shaders, plus real compiler validation, headless simulation inspection, and live Kiseki Studio control."
    })
}

fn handle_resources_list() -> Value {
    let resources: Vec<Value> = all_guides()
        .iter()
        .map(|g| {
            json!({
                "uri": g.uri,
                "name": g.title,
                "description": g.description,
                "mimeType": "text/markdown"
            })
        })
        .collect();
    json!({ "resources": resources })
}

fn handle_resources_read(params: &Value) -> Result<Value, (i32, String)> {
    let uri = params
        .get("uri")
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, "missing resource 'uri'".to_owned()))?;
    let guide = find_guide(uri).ok_or_else(|| (-32002, format!("unknown resource URI: '{uri}'")))?;
    Ok(json!({
        "contents": [{
            "uri": guide.uri,
            "mimeType": "text/markdown",
            "text": guide.content
        }]
    }))
}

fn handle_prompts_list() -> Value {
    PROMPTS_SCHEMA
        .get_or_init(|| {
            serde_json::from_str(PROMPTS_SCHEMA_JSON)
                .unwrap_or_else(|_| json!({ "prompts": [] }))
        })
        .clone()
}

fn handle_prompts_get(params: &Value) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| (-32602, "missing prompt 'name'".to_owned()))?;
    let concept = params
        .get("arguments")
        .and_then(|a| a.get("concept"))
        .and_then(Value::as_str)
        .unwrap_or("a new Kiseki showcase");

    let text = match name {
        "author_spell_card" => format!(
            "Author a Kiseki `.dmk` spell card for: {concept}.\n\
             Steps:\n\
             1. Call `get_guide` with topic `spells` and `danmaku`.\n\
             2. Keep `.dmk` strictly decoupled from concrete `.world` entity names (use `import asset`, `import anchor`, `import tag`).\n\
             3. Validate with `validate_dmk` until 0 errors.\n\
             4. Run `inspect_spell` to verify non-zero active units, reasonable 3D bounds, and trigger hits.\n\
             5. If Kiseki Studio is running, call `studio_open_scene` and `studio_control` to preview live."
        ),
        "author_world_arena" => format!(
            "Author a Kiseki `.world` scenario for: {concept}.\n\
             Steps:\n\
             1. Call `get_guide` with topic `worlds`.\n\
             2. Define `spawn_origin`, moving `entity` blocks with semantic `tag:` labels, and any voxel/solid barriers.\n\
             3. Validate with `validate_world` until 0 errors.\n\
             4. Verify paired simulation with `inspect_spell`."
        ),
        "author_custom_shader" => format!(
            "Author a custom Kiseki `.wgsl` shader for: {concept}.\n\
             Steps:\n\
             1. Call `get_guide` with topic `rendering`.\n\
             2. Preserve the 80-byte ExportInstanceAbi vertex locations 0..=4 and `@group(0) @binding(0)` CameraUniform.\n\
             3. Declare custom shapes with `// @atlas <id> = <symbol>` so `.dmk` files can import them."
        ),
        unknown => return Err((-32602, format!("unknown prompt: '{unknown}'"))),
    };

    Ok(json!({
        "description": format!("Kiseki authoring prompt: {name}"),
        "messages": [{
            "role": "user",
            "content": {
                "type": "text",
                "text": text
            }
        }]
    }))
}

fn handle_tools_list() -> Value {
    TOOLS_SCHEMA
        .get_or_init(|| {
            serde_json::from_str(TOOLS_SCHEMA_JSON).unwrap_or_else(|_| json!({ "tools": [] }))
        })
        .clone()
}

fn tool_get_guide(args: &Value) -> Result<String, String> {
    let topic = args
        .get("topic")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument 'topic'".to_owned())?;
    let guide = find_guide(topic).ok_or_else(|| {
        format!(
            "unknown guide topic '{topic}'. Available topics: spells, danmaku, worlds, rendering, workflow"
        )
    })?;
    Ok(guide.content.to_owned())
}

fn tool_validate_dmk(args: &Value) -> Result<String, String> {
    let source = args
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument 'source'".to_owned())?;
    let report = validate_dmk_source(source);
    pretty_json(&report)
}

fn tool_validate_world(args: &Value) -> Result<String, String> {
    let source = args
        .get("source")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument 'source'".to_owned())?;
    let report = validate_world_source(source);
    pretty_json(&report)
}

fn tool_inspect_spell(args: &Value) -> Result<String, String> {
    let dmk_source = args
        .get("dmk_source")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument 'dmk_source'".to_owned())?;
    let world_source = args.get("world_source").and_then(Value::as_str);
    let sample_times: Option<Vec<f64>> = args
        .get("sample_times")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(Value::as_f64).collect());
    let report = inspect_spell_simulation(dmk_source, world_source, sample_times.as_deref())?;
    pretty_json(&report)
}

fn tool_list_workspace_assets(args: &Value) -> Result<String, String> {
    let root = args.get("workspace_root").and_then(Value::as_str);
    let report = list_workspace_assets(root)?;
    pretty_json(&report)
}

fn tool_text_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": text
        }],
        "isError": is_error
    })
}

fn pretty_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map_err(|err| format!("failed to serialize JSON response: {err}"))
}
