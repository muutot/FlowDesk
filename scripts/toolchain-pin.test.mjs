// Keep every workflow's Rust and Node toolchain pin aligned with the single
// repository source of truth: rust-toolchain.toml and .nvmrc.
import { describe, expect, it } from "vitest";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repoRoot = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
const workflowDir = path.join(repoRoot, ".github", "workflows");

function actionStepBlocks(text, actionName) {
  const lines = text.split(/\r?\n/);
  const blocks = [];
  for (let index = 0; index < lines.length; index++) {
    if (!lines[index].includes(`uses: ${actionName}`)) continue;
    const indent = lines[index].match(/^(\s*)/)[1].length;
    let end = index + 1;
    while (end < lines.length) {
      const line = lines[end];
      if (
        line.trim() &&
        line.match(/^(\s*)/)[1].length <= indent &&
        line.trim().startsWith("- ")
      ) {
        break;
      }
      end++;
    }
    blocks.push(lines.slice(index, end).join("\n"));
  }
  return blocks;
}

function workflowTexts() {
  return readdirSync(workflowDir)
    .filter((name) => name.endsWith(".yml") || name.endsWith(".yaml"))
    .map((name) => ({
      name,
      text: readFileSync(path.join(workflowDir, name), "utf8"),
    }));
}

describe("toolchain pins", () => {
  it("uses npm as the single frontend package manager", () => {
    expect(existsSync(path.join(repoRoot, "package-lock.json"))).toBe(true);
    expect(existsSync(path.join(repoRoot, "pnpm-lock.yaml"))).toBe(false);
  });

  it("keeps rust-toolchain.toml and .nvmrc on concrete versions", () => {
    const rustChannel = readFileSync(
      path.join(repoRoot, "rust-toolchain.toml"),
      "utf8",
    ).match(/^channel\s*=\s*"([^"]+)"/m)?.[1];
    const nodeVersion = readFileSync(
      path.join(repoRoot, ".nvmrc"),
      "utf8",
    ).trim();
    expect(rustChannel).toMatch(/^\d+\.\d+\.\d+$/);
    expect(nodeVersion).toMatch(/^\d+\.\d+\.\d+$/);
  });

  it("runs every dtolnay/rust-toolchain step with the rust-toolchain.toml channel", () => {
    const channel = readFileSync(
      path.join(repoRoot, "rust-toolchain.toml"),
      "utf8",
    ).match(/^channel\s*=\s*"([^"]+)"/m)?.[1];
    expect(channel).toBeTruthy();
    let steps = 0;
    for (const { name, text } of workflowTexts()) {
      for (const block of actionStepBlocks(text, "dtolnay/rust-toolchain")) {
        steps++;
        expect(
          block,
          `${name}: toolchain must match rust-toolchain.toml`,
        ).toMatch(
          new RegExp(
            `^\\s+toolchain:\\s*["']?${channel.replaceAll(".", "\\.")}["']?\\s*$`,
            "m",
          ),
        );
      }
    }
    expect(steps).toBeGreaterThanOrEqual(2);
  });

  it("runs every actions/setup-node step with the .nvmrc version", () => {
    const nodeVersion = readFileSync(
      path.join(repoRoot, ".nvmrc"),
      "utf8",
    ).trim();
    expect(nodeVersion).toBeTruthy();
    let steps = 0;
    for (const { name, text } of workflowTexts()) {
      for (const block of actionStepBlocks(text, "actions/setup-node")) {
        steps++;
        expect(block, `${name}: node-version must match .nvmrc`).toMatch(
          new RegExp(
            `^\\s+node-version:\\s*["']?${nodeVersion.replaceAll(".", "\\.")}["']?\\s*$`,
            "m",
          ),
        );
      }
    }
    expect(steps).toBeGreaterThanOrEqual(2);
  });
});
