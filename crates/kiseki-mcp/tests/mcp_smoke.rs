//! Integration smoke tests for `kiseki-mcp` JSON-RPC protocol, guides, headless inspection,
//! and loopback Studio bridge communication.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread;

use kiseki_mcp::{HttpMcpResponse, McpServer, StudioBackend};
use serde_json::{Value, json};

fn call(server: &McpServer, req: Value) -> Value {
    let raw = server
        .handle_line(&req.to_string())
        .expect("JSON-RPC request with id must produce a response");
    serde_json::from_str(&raw).expect("valid JSON-RPC response")
}

#[test]
fn initialize_resources_prompts_and_tools_listing() {
    let server = McpServer::with_studio_addr("127.0.0.1:1");

    let init = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
    );
    assert_eq!(init["result"]["serverInfo"]["name"], "kiseki-mcp");

    // Notification must produce no response.
    assert!(
        server
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );

    let resources = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/list" }),
    );
    let list = resources["result"]["resources"].as_array().expect("resources array");
    assert_eq!(list.len(), 5);

    let read = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "resources/read",
            "params": { "uri": "kiseki://guides/spells" }
        }),
    );
    let text = read["result"]["contents"][0]["text"].as_str().expect("guide markdown");
    assert!(text.contains("extern {"));

    let prompts = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 4, "method": "prompts/list" }),
    );
    assert_eq!(prompts["result"]["prompts"].as_array().expect("prompts").len(), 3);

    let prompt = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "prompts/get",
            "params": { "name": "author_spell_card", "arguments": { "concept": "ice prism" } }
        }),
    );
    assert!(
        prompt["result"]["messages"][0]["content"]["text"]
            .as_str()
            .expect("prompt text")
            .contains("ice prism")
    );

    let tools = call(
        &server,
        json!({ "jsonrpc": "2.0", "id": 6, "method": "tools/list" }),
    );
    let tool_names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for expected in [
        "get_guide",
        "validate_dmk",
        "validate_world",
        "inspect_spell",
        "list_workspace_assets",
        "studio_status",
        "studio_open_scene",
        "studio_control",
    ] {
        assert!(tool_names.contains(&expected), "missing tool {expected}");
    }
}

#[test]
fn validate_and_inspect_real_sentinel_prism_spell_and_world() {
    let server = McpServer::with_studio_addr("127.0.0.1:1");
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();

    let dmk_source =
        std::fs::read_to_string(repo_root.join("assets/spells/sentinel_prism.dmk"))
            .expect("read sentinel_prism.dmk");
    let world_source =
        std::fs::read_to_string(repo_root.join("assets/worlds/sentinel_prism.world"))
            .expect("read sentinel_prism.world");

    // 1. validate_dmk (valid)
    let val_ok = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": "validate_dmk", "arguments": { "source": dmk_source } }
        }),
    );
    assert_eq!(val_ok["result"]["isError"], false);
    let val_json: Value = serde_json::from_str(
        val_ok["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert_eq!(val_json["valid"], true);
    assert_eq!(val_json["worldDirective"], "sentinel_prism");

    // 2. validate_dmk (invalid)
    let val_bad = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": { "name": "validate_dmk", "arguments": { "source": "shot broken { unknown: 1 }" } }
        }),
    );
    let bad_json: Value = serde_json::from_str(
        val_bad["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert_eq!(bad_json["valid"], false);
    assert!(!bad_json["diagnostics"].as_array().expect("diags").is_empty());

    // 3. validate_world
    let val_world = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 12,
            "method": "tools/call",
            "params": { "name": "validate_world", "arguments": { "source": world_source } }
        }),
    );
    let world_json: Value = serde_json::from_str(
        val_world["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert_eq!(world_json["valid"], true);

    // 4. inspect_spell (headless deterministic simulation + proximity trigger splits)
    let inspect = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 13,
            "method": "tools/call",
            "params": {
                "name": "inspect_spell",
                "arguments": {
                    "dmk_source": dmk_source,
                    "world_source": world_source,
                    "sample_times": [0.5, 2.0, 4.0]
                }
            }
        }),
    );
    assert_eq!(inspect["result"]["isError"], false, "inspect={inspect}");
    let rep: Value = serde_json::from_str(
        inspect["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert!(rep["totalSpawns"].as_u64().expect("totalSpawns") >= 192);
    assert!(rep["transitionedUnits"].as_u64().expect("transitionedUnits") > 0);
    assert_eq!(rep["samples"].as_array().expect("samples").len(), 3);
    assert!(rep["samples"][1]["activeUnits"].as_u64().expect("active") > 0);

    // 5. list_workspace_assets
    let assets = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 14,
            "method": "tools/call",
            "params": {
                "name": "list_workspace_assets",
                "arguments": { "workspace_root": repo_root.to_string_lossy() }
            }
        }),
    );
    let assets_json: Value = serde_json::from_str(
        assets["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert!(
        assets_json["spells"]
            .as_array()
            .expect("spells")
            .iter()
            .any(|v| v.as_str() == Some("spells/sentinel_prism.dmk"))
    );
}

#[test]
fn studio_live_bridge_client_roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral loopback port");
    let addr = listener.local_addr().expect("local addr").to_string();

    let handle = thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).expect("read");
            let req_text = String::from_utf8_lossy(&buf[..n]);
            let body = if req_text.starts_with("GET /v1/status") {
                r#"{"workspaceName":"assets","renderStyle":"3d","activeUnits":128}"#
            } else {
                r#"{"workspaceName":"assets","renderStyle":"2d","simTime":3.5}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).expect("write");
        }
    });

    let server = McpServer::with_studio_addr(&addr);
    let status = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": { "name": "studio_status", "arguments": {} }
        }),
    );
    assert_eq!(status["result"]["isError"], false);
    let status_json: Value = serde_json::from_str(
        status["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert_eq!(status_json["activeUnits"], 128);

    let ctrl = call(
        &server,
        json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "studio_control",
                "arguments": { "renderStyle": "2d", "simTime": 3.5 }
            }
        }),
    );
    assert_eq!(ctrl["result"]["isError"], false);
    let ctrl_json: Value = serde_json::from_str(
        ctrl["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("json");
    assert_eq!(ctrl_json["renderStyle"], "2d");
    assert_eq!(ctrl_json["simTime"], 3.5);

    handle.join().expect("mock bridge thread");
}

struct InMemoryStudioBackend;

impl StudioBackend for InMemoryStudioBackend {
    fn status(&self) -> Result<Value, String> {
        Ok(json!({ "workspaceName": "assets", "renderStyle": "3d", "activeUnits": 42 }))
    }

    fn open_scene(&self, _args: &Value) -> Result<Value, String> {
        Ok(json!({ "opened": true }))
    }

    fn control(&self, _args: &Value) -> Result<Value, String> {
        Ok(json!({ "controlled": true }))
    }
}

#[test]
fn streamable_http_body_and_in_process_backend() {
    let server = McpServer::with_backend(InMemoryStudioBackend);

    // 1. Notification returns 202 Accepted (empty body).
    assert_eq!(
        server.handle_http_body(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        HttpMcpResponse::Accepted
    );

    // 2. Single tool call runs directly against in-process backend.
    let resp = match server.handle_http_body(
        &json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "studio_status", "arguments": {} }
        })
        .to_string(),
    ) {
        HttpMcpResponse::Json(body) => serde_json::from_str::<Value>(&body).expect("json"),
        other => panic!("expected Json response, got {other:?}"),
    };
    assert_eq!(resp["id"], 7);
    assert_eq!(resp["result"]["isError"], false);
    let inner: Value = serde_json::from_str(
        resp["result"]["content"][0]["text"].as_str().expect("text"),
    )
    .expect("inner json");
    assert_eq!(inner["activeUnits"], 42);

    // 3. Batch containing notification + ping returns 1-element array.
    let batch = match server.handle_http_body(
        r#"[{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":8,"method":"ping"}]"#,
    ) {
        HttpMcpResponse::Json(body) => serde_json::from_str::<Value>(&body).expect("json"),
        other => panic!("expected Json batch response, got {other:?}"),
    };
    let arr = batch.as_array().expect("batch array");
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["id"], 8);

    // 4. Malformed JSON returns BadRequest.
    assert!(matches!(
        server.handle_http_body("{not valid json"),
        HttpMcpResponse::BadRequest(_)
    ));
}

#[test]
fn mcp_guides_dmk_recipes_and_world_examples_compile_cleanly() {
    fn extract_fenced_blocks<'a>(md: &'a str, lang: &str) -> Vec<&'a str> {
        let mut out = Vec::new();
        let fence = format!("```{lang}");
        let mut rest = md;
        while let Some(start) = rest.find(&fence) {
            let after_fence = &rest[start + fence.len()..];
            let Some(nl) = after_fence.find('\n') else {
                break;
            };
            let body_start = &after_fence[nl + 1..];
            let Some(end) = body_start.find("```") else {
                break;
            };
            out.push(&body_start[..end]);
            rest = &body_start[end + 3..];
        }
        out
    }

    let danmaku_md = include_str!("../guides/danmaku.md");
    let dmk_blocks = extract_fenced_blocks(danmaku_md, "dmk");
    assert!(dmk_blocks.len() >= 4, "expected >= 4 complete .dmk recipes in danmaku.md");
    let mut resolver = kiseki_dsl::MemoryModuleResolver::new();
    for (idx, block) in dmk_blocks.iter().enumerate() {
        if block.trim_start().starts_with("// ../lib/common.dmk") {
            resolver.insert("lib/common.dmk", *block);
            continue;
        }
        kiseki_dsl::compile_dmk_to_program_with_resolver(
            block,
            "patterns/recipe.dmk",
            kiseki_dsl::CompileBudget::default(),
            &std::collections::HashMap::new(),
            &resolver,
        )
        .unwrap_or_else(|e| panic!("danmaku.md recipe #{idx} failed to compile: {e}\n{block}"));
    }

    let worlds_md = include_str!("../guides/worlds.md");
    let world_blocks = extract_fenced_blocks(worlds_md, "world");
    assert!(!world_blocks.is_empty(), "expected >= 1 complete .world example in worlds.md");
    for (idx, block) in world_blocks.iter().enumerate() {
        kiseki_world::parse_world_script(block)
            .unwrap_or_else(|e| panic!("worlds.md example #{idx} failed to parse: {e}\n{block}"));
    }
}
