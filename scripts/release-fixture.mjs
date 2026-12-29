// Shared fixture files for release-script tests. Every version anchor and
// RELEASE.md are included so tests exercise the full release guard without
// touching the real repository.
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

import { versionCsv } from "./check-release-version.mjs";

export const FIXTURE_DATE = "2026-12-29";

export function releaseNotes(version, commitHash = "01234567") {
  return [
    `# FlowDesk v${version}`,
    "",
    "> 测试发布摘要。",
    ">",
    `> Released: ${FIXTURE_DATE}`,
    "",
    "---",
    "",
    "## 主要变化",
    "",
    `- **测试条目** — 说明测试发布内容 | [\`${commitHash}\`](https://github.com/muutot/FlowDesk/commit/${commitHash})`,
    "",
    "---",
    "",
    "## 构建产物",
    "",
    "- **主程序**: `flowdesk-desktop.exe`",
    `- **NSIS 安装包**: \`FlowDesk_${version}_x64-setup.exe\``,
    "- **校验和**: `sha256sums.txt`",
    "",
  ].join("\n");
}

export function fixtureFiles(version = "3.8.0", { commitHash } = {}) {
  const csv = versionCsv(version);
  return {
    version: `${version}\n`,
    "package.json": `${JSON.stringify(
      { name: "flowdesk", version, private: true },
      null,
      2,
    )}\n`,
    "package-lock.json": `${JSON.stringify(
      {
        name: "flowdesk",
        version,
        lockfileVersion: 3,
        requires: true,
        packages: {
          "": { name: "flowdesk", version },
        },
      },
      null,
      2,
    )}\n`,
    "Cargo.toml": [
      "[workspace]",
      'resolver = "2"',
      'members = ["src-tauri"]',
      "",
      "[package]",
      'name = "flowdesk"',
      `version = "${version}"`,
      'edition = "2021"',
      "",
    ].join("\n"),
    "src-tauri/Cargo.toml": [
      "[package]",
      'name = "flowdesk-desktop"',
      `version = "${version}"`,
      'edition = "2021"',
      "",
    ].join("\n"),
    "Cargo.lock": [
      "version = 4",
      "",
      "[[package]]",
      'name = "flowdesk"',
      `version = "${version}"`,
      "dependencies = [",
      ' "axum",',
      "]",
      "",
      "[[package]]",
      'name = "flowdesk-desktop"',
      `version = "${version}"`,
      "dependencies = [",
      ' "flowdesk",',
      "]",
      "",
      "[[package]]",
      'name = "flowdesk-common"',
      'version = "0.1.0"',
      "",
    ].join("\n"),
    "src-tauri/tauri.conf.json": `${JSON.stringify(
      { productName: "FlowDesk", version },
      null,
      2,
    )}\n`,
    "README.md": [
      "# FlowDesk",
      "",
      `| \`GET\` | \`/api/version\` | \`{"version": "${version}", "name": "flowdesk"}\` |`,
      "",
      "```text",
      `└── version                   # ${version}`,
      "```",
      "",
    ].join("\n"),
    "DEVELOPMENT.md": [
      "# FlowDesk 项目开发规范",
      "",
      `- 版本号目前为 \`${version}\`，发布时需同步。`,
      "",
    ].join("\n"),
    "static/icon/app.rc": [
      'app ICON "static/icon/app.ico"',
      "1 VERSIONINFO",
      `FILEVERSION ${csv}`,
      `PRODUCTVERSION ${csv}`,
      "BEGIN",
      "END",
      "",
    ].join("\n"),
    "CHANGELOG.md": [
      `## [${version}]`,
      "",
      "- fixture release note",
      "",
    ].join("\n"),
    "RELEASE.md": releaseNotes(version, commitHash),
  };
}

export function writeFixtureFiles(root, files) {
  for (const [name, content] of Object.entries(files)) {
    const target = path.join(root, name);
    mkdirSync(path.dirname(target), { recursive: true });
    writeFileSync(target, content);
  }
}
