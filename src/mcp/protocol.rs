use super::tools::{self, ToolClock};
use super::MAX_RESPONSE_BYTES;
use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

pub const SERVER_NAME: &str = "flowdesk-mcp";
pub const LATEST_PROTOCOL_VERSION: &str = "2025-06-18";
pub const SUPPORTED_PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
pub const SERVER_INSTRUCTIONS: &str = "FlowDesk 流迹本地只读 MCP：只返回聚合统计，不写文件、不监听端口、不创建 WebView、不联网。FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。工具不返回待办标题、备注、进展文本、窗口标题、逐键明细、路径、令牌、配置或网卡硬件信息；缺失或损坏的数据会以 no_data / unknown_seconds / isError 失败关闭。";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

fn response_ok(id: Value, result: Value) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
    .unwrap_or_else(|_| "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"Internal error\"}}".to_string())
}

fn response_error(id: Value, code: i64, message: &str) -> String {
    serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message},
    }))
    .unwrap_or_else(|_| "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32603,\"message\":\"Internal error\"}}".to_string())
}

fn tool_error_result(code: &str, message: &str) -> Value {
    let text = serde_json::to_string(&json!({"error": code, "message": message}))
        .unwrap_or_else(|_| "{\"error\":\"internal_error\"}".to_string());
    json!({
        "content": [{"type": "text", "text": text}],
        "isError": true
    })
}

fn valid_id(id: &Value) -> bool {
    matches!(id, Value::Null | Value::String(_) | Value::Number(_))
}

fn params_object(params: Option<&Value>) -> Result<Map<String, Value>, &'static str> {
    match params {
        None | Some(Value::Null) => Ok(Map::new()),
        Some(Value::Object(map)) => Ok(map.clone()),
        Some(_) => Err("params 必须是 JSON 对象"),
    }
}

fn call_tool_response(
    id: Value,
    params: &Value,
    data_root: &Path,
    clock: ToolClock,
) -> String {
    let params = match params_object(Some(params)) {
        Ok(params) => params,
        Err(message) => return response_error(id, INVALID_PARAMS, message),
    };
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return response_error(id, INVALID_PARAMS, "缺少工具名 name");
    };
    if !tools::tool_exists(name) {
        return response_error(id, INVALID_PARAMS, &format!("未知工具：{name}"));
    }
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(value) if value.is_object() => value.clone(),
        Some(_) => return response_error(id, INVALID_PARAMS, "arguments 必须是 JSON 对象"),
    };
    match tools::call_tool(name, &args, data_root, clock) {
        Ok(result) => {
            let compact = match serde_json::to_string(&result) {
                Ok(compact) => compact,
                Err(_) => {
                    return response_ok(
                        id,
                        tool_error_result("internal_error", "无法序列化工具结果"),
                    )
                }
            };
            if compact.len() > MAX_RESPONSE_BYTES {
                return response_ok(
                    id,
                    tool_error_result(
                        "response_too_large",
                        &format!("工具结果超过 {MAX_RESPONSE_BYTES} 字节上限，请缩小日期范围或 top_n"),
                    ),
                );
            }
            response_ok(
                id,
                json!({
                    "content": [{"type": "text", "text": compact}],
                    "structuredContent": result,
                    "isError": false,
                }),
            )
        }
        Err(error) if error.code == "invalid_params" => {
            response_error(id, INVALID_PARAMS, &error.message)
        }
        Err(error) => response_ok(id, tool_error_result(error.code, &error.message)),
    }
}

/// Handle one newline-delimited JSON-RPC message. Returns `None` for
/// notifications (no response) and an owned response line otherwise.
pub fn handle_line_at(line: &str, data_root: &Path, clock: ToolClock) -> Option<String> {
    let value: Value = match serde_json::from_str(line) {
        Ok(value) => value,
        Err(_) => return Some(response_error(Value::Null, PARSE_ERROR, "Parse error")),
    };
    let Some(object) = value.as_object() else {
        return Some(response_error(
            Value::Null,
            INVALID_REQUEST,
            "Invalid Request",
        ));
    };
    let id_present = object.contains_key("id");
    let id = object.get("id").cloned().unwrap_or(Value::Null);
    if id_present && !valid_id(&id) {
        return Some(response_error(
            Value::Null,
            INVALID_REQUEST,
            "Invalid Request",
        ));
    }
    let error_id = if id_present { id.clone() } else { Value::Null };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(response_error(error_id, INVALID_REQUEST, "Invalid Request"));
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Some(response_error(error_id, INVALID_REQUEST, "Invalid Request"));
    };
    if !id_present || method.starts_with("notifications/") {
        return None;
    }
    let params = object.get("params");
    match method {
        "initialize" => {
            let params = match params_object(params) {
                Ok(params) => params,
                Err(message) => return Some(response_error(id, INVALID_PARAMS, message)),
            };
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            let protocol_version = SUPPORTED_PROTOCOL_VERSIONS
                .iter()
                .find(|version| **version == requested)
                .copied()
                .unwrap_or(LATEST_PROTOCOL_VERSION);
            Some(response_ok(
                id,
                json!({
                    "protocolVersion": protocol_version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": SERVER_INSTRUCTIONS,
                }),
            ))
        }
        "ping" => Some(response_ok(id, json!({}))),
        "tools/list" => {
            if let Err(message) = params_object(params) {
                return Some(response_error(id, INVALID_PARAMS, message));
            }
            Some(response_ok(id, json!({"tools": tools::definitions()})))
        }
        "tools/call" => Some(call_tool_response(
            id,
            params.unwrap_or(&Value::Null),
            data_root,
            clock,
        )),
        _ => Some(response_error(
            id,
            METHOD_NOT_FOUND,
            &format!("Method not found: {method}"),
        )),
    }
}

/// Serve newline-delimited JSON-RPC until EOF. Nothing is written to stdout
/// except protocol responses; no threads, timers or listeners are started.
pub fn run_stdio_io<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    data_root: &Path,
    mut clock: impl FnMut() -> ToolClock,
) -> i32 {
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return 0,
            Ok(_) => {}
            Err(_) => return 1,
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(response) = handle_line_at(trimmed, data_root, clock()) {
            if writeln!(writer, "{response}").is_err() || writer.flush().is_err() {
                return 1;
            }
        }
    }
}

pub fn run_stdio(data_root: PathBuf) -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let reader = std::io::BufReader::new(stdin.lock());
    let writer = stdout.lock();
    run_stdio_io(reader, writer, &data_root, ToolClock::from_now)
}
