import { describe, expect, it } from "vitest";
import fs from "node:fs";

const read = (path) => fs.readFileSync(new URL(path, import.meta.url), "utf8");
const readJson = (path) => JSON.parse(read(path));

const PRIVACY_SENTENCE =
  "FlowDesk 自身不联网，但 MCP 客户端可能把工具结果发给模型提供方。";
const TOOLS = [
  "get_day_summary",
  "get_range_summary",
  "get_timeline_summary",
  "get_todo_review_context",
  "get_data_inventory",
];

const productionSources = [
  "mod.rs",
  "protocol.rs",
  "snapshot.rs",
  "tools.rs",
].map((name) => [name, read(`../src/mcp/${name}`)]);
const allMcpRust = productionSources.map(([, source]) => source).join("\n");
const toolsRs = read("../src/mcp/tools.rs");
const skills = read("../mcp/SKILL.md");
const readme = read("../README.md");
const privacyTsx = read("./PrivacySettings.tsx");
const mainRs = read("../src-tauri/src/main.rs");
const tauriConfig = readJson("../src-tauri/tauri.conf.json");
const configExample = readJson("../mcp/config.example.json");

describe("本地只读 MCP 入口", () => {
  it("在 app::run() 前分流且不初始化桌面窗口/托盘/单实例", () => {
    const branch = mainRs.indexOf("if let Some(code) = mcp_stdio_exit_code()");
    const run = mainRs.indexOf("app::run();");
    expect(branch).toBeGreaterThan(-1);
    expect(run).toBeGreaterThan(-1);
    expect(branch).toBeLessThan(run);
    const helper = mainRs.slice(mainRs.indexOf("fn mcp_stdio_exit_code()"));
    expect(helper).toContain("flowdesk::mcp::mcp_data_root");
    expect(helper).toContain("flowdesk::mcp::run_stdio");
    expect(helper).not.toMatch(
      /tauri|single_instance|app::run|create_window|Webview|tray|notification|logging/i,
    );
  });

  it("MCP 生产代码不监听端口、不创建 WebView、不轮询或联网", () => {
    for (const [name, source] of productionSources) {
      expect(source, name).not.toMatch(
        /std::net|TcpListener|TcpStream|UdpSocket|reqwest|hyper::|ureq|tauri::|wry::|WebviewWindow|thread::spawn|tokio|Command::new|setInterval|setTimeout/,
      );
    }
    expect(allMcpRust).not.toContain("TcpListener");
    // SQLite 只在临时副本上查询，源目录永远不会交给 SQLite 打开。
    const snapshotRs = read("../src/mcp/snapshot.rs");
    expect(snapshotRs).toContain("copy_sqlite_snapshot");
    expect(snapshotRs).toContain("struct TempGuard");
    expect(snapshotRs).toContain("quick_check");
    expect(snapshotRs).toContain("user_version");
    expect(snapshotRs).toContain('let suffixes = ["", "-wal", "-journal"];');
    expect(snapshotRs).not.toContain('["", "-wal", "-journal", "-shm"]');
  });

  it("只暴露五个带 readOnlyHint 的只读工具，没有写工具", () => {
    const defined = [...toolsRs.matchAll(/"name":\s*"(get_[a-z_]+)"/g)].map(
      (match) => match[1],
    );
    expect(new Set(defined)).toEqual(new Set(TOOLS));
    expect(defined).toHaveLength(TOOLS.length);
    expect(toolsRs).toContain('"readOnlyHint": true');
    expect(toolsRs).toContain('"destructiveHint": false');
    expect(toolsRs).not.toMatch(
      /"name":\s*"get_[a-z_]*(write|create|update|delete|remove|set_)[a-z_]*"/,
    );
    expect(toolsRs).toContain(PRIVACY_SENTENCE);
    expect(toolsRs).toContain("titles_included");
    expect(toolsRs).toContain("notes_included");
    expect(toolsRs).toContain("unknown_seconds");
  });

  it("Skill 与客户端配置示例随包提供并包含隐私披露和提示词模板", () => {
    expect(skills).toContain(PRIVACY_SENTENCE);
    expect(skills).toContain("readOnlyHint: true");
    expect(skills).toContain("今日简报");
    expect(skills).toContain("本周回顾");
    expect(skills).toContain("对比上周");
    expect(skills).toContain("unknown_seconds");
    expect(skills).toContain("no_data");
    expect(skills).toContain("--mcp-stdio");
    for (const name of TOOLS) {
      expect(skills, name).toContain(name);
    }
    expect(configExample.mcpServers.flowdesk.command).toMatch(
      /flowdesk-desktop\.exe$/,
    );
    expect(configExample.mcpServers.flowdesk.args).toContain("--mcp-stdio");

    const resources = tauriConfig.bundle.resources;
    expect(resources["../mcp/SKILL.md"]).toBe("mcp/SKILL.md");
    expect(resources["../mcp/config.example.json"]).toBe(
      "mcp/config.example.json",
    );
  });

  it("README 与设置页声明隐私边界并逐工具列出返回字段", () => {
    expect(readme).toContain("### 本地只读 MCP 与 Agent Skill");
    expect(readme).toContain(PRIVACY_SENTENCE);
    expect(readme).toContain("不返回待办标题、备注、标签或进展文本");
    expect(readme).toContain("unknown_seconds");
    expect(readme).toContain("64 KiB");
    for (const name of TOOLS) {
      expect(readme, name).toContain(name);
    }
    expect(privacyTsx).toContain("本地只读 MCP");
    expect(privacyTsx).toContain(PRIVACY_SENTENCE);
    expect(privacyTsx).toContain("工具与返回字段");
    expect(privacyTsx).toContain("不返回待办标题、备注、标签或进展内容");
    expect(privacyTsx).not.toContain("setInterval");
    expect(privacyTsx).not.toContain("setTimeout");
    for (const name of TOOLS) {
      expect(privacyTsx, name).toContain(name);
    }
  });
});
