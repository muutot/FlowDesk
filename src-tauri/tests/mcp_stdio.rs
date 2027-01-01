use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "flowdesk-mcp-stdio-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_flowdesk-desktop")
}

fn run_session(data_root: &Path, requests: &[Value]) -> (i32, String, String) {
    let mut child = Command::new(binary())
        .arg("--mcp-stdio")
        .arg("--data-dir")
        .arg(data_root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn flowdesk-desktop --mcp-stdio");
    {
        let stdin = child.stdin.as_mut().expect("piped stdin");
        for request in requests {
            writeln!(stdin, "{}", serde_json::to_string(request).unwrap()).unwrap();
        }
        stdin.flush().unwrap();
    }
    // Dropping stdin closes the pipe so the process observes EOF and exits.
    let output = child.wait_with_output().expect("wait for mcp stdio exit");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn mcp_stdio_entry_serves_read_only_tools_without_window_or_data_writes() {
    let temp = TempDir::new("empty");
    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "flowdesk-test", "version": "1.0"}
            }
        }),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}}),
        json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {"name": "get_data_inventory", "arguments": {}}
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {"name": "get_day_summary", "arguments": {"date": "2026-12-30"}}
        }),
    ];
    let (code, stdout, stderr) = run_session(&temp.path, &requests);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");

    let responses: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid JSON-RPC line"))
        .collect();
    assert_eq!(responses.len(), 4);

    let init = &responses[0];
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "flowdesk-mcp");
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。"));

    let tools = responses[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    for tool in tools {
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
    }

    let inventory = &responses[2]["result"];
    assert_eq!(inventory["isError"], false);
    let inventory_json: Value =
        serde_json::from_str(inventory["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(inventory_json["no_data"], true);
    assert_eq!(inventory_json["privacy"]["read_only"], true);
    assert_eq!(
        inventory_json["privacy"]["privacy_note"],
        "FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。"
    );

    let day = &responses[3]["result"];
    assert_eq!(day["isError"], false);
    let day_json: Value =
        serde_json::from_str(day["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(day_json["status"], "no_data");
    assert_eq!(day_json["input"]["keys"], Value::Null);

    // The read-only entry must not create databases, settings or temp files in
    // the data directory.
    assert!(fs::read_dir(&temp.path).unwrap().next().is_none());
}

#[test]
fn mcp_stdio_entry_reads_todo_review_without_changing_files() {
    let temp = TempDir::new("todos");
    let todos_path = temp.path.join("todos.json");
    let todos = json!({
        "version": 10,
        "items": [{
            "id": "t1",
            "title": "PRIVATE_TITLE_XYZ",
            "notes": "PRIVATE_NOTE_XYZ",
            "done": false,
            "archived": false,
            "created_at": "2026-12-01T08:00:00+08:00",
            "priority": 0,
            "tags": [],
            "progress": []
        }]
    });
    let text = serde_json::to_string(&todos).unwrap();
    fs::write(&todos_path, &text).unwrap();
    let metadata_before = fs::metadata(&todos_path).unwrap();
    let modified_before = metadata_before.modified().unwrap();
    let len_before = metadata_before.len();

    let requests = vec![
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": "2024-11-05"}
        }),
        json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "get_todo_review_context",
                "arguments": {"date": "2026-12-30"}
            }
        }),
    ];
    let (code, stdout, stderr) = run_session(&temp.path, &requests);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    assert!(!stdout.contains("PRIVATE_TITLE_XYZ"));
    assert!(!stdout.contains("PRIVATE_NOTE_XYZ"));
    let responses: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(responses.len(), 2);
    assert_eq!(responses[0]["result"]["protocolVersion"], "2024-11-05");
    let review = &responses[1]["result"];
    assert_eq!(review["isError"], false);
    let review_json: Value =
        serde_json::from_str(review["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(review_json["todos"]["total_count"], 1);
    assert_eq!(review_json["todos"]["active_count"], 1);
    assert_eq!(review_json["titles_included"], false);
    assert_eq!(review_json["notes_included"], false);
    assert_eq!(review_json["load"]["status"], "partial");
    assert_eq!(review_json["load"]["actual_available"], false);
    assert_eq!(review_json["load"]["sessions_status"], "no_data");

    let metadata_after = fs::metadata(&todos_path).unwrap();
    assert_eq!(metadata_after.len(), len_before);
    assert_eq!(metadata_after.modified().unwrap(), modified_before);
    assert_eq!(fs::read_to_string(&todos_path).unwrap(), text);
    let entries: Vec<String> = fs::read_dir(&temp.path)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(entries, vec!["todos.json".to_string()]);
}

#[test]
fn mcp_stdio_entry_exits_on_immediate_eof_and_reports_bad_arguments() {
    let temp = TempDir::new("eof");
    let (code, stdout, stderr) = run_session(&temp.path, &[]);
    assert_eq!(code, 0, "stderr: {stderr}");
    assert!(stdout.is_empty());
    assert!(stderr.is_empty());

    let output = Command::new(binary())
        .args(["--mcp-stdio", "--data-dir"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("spawn with missing --data-dir value");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("--data-dir"), "stderr: {stderr}");
}
