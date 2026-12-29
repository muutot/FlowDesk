import { afterEach, describe, expect, it } from "vitest";
import { execFileSync, spawnSync } from "node:child_process";
import {
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { installGitHooks } from "../install-git-hooks.mjs";

const hooksDir = path.dirname(fileURLToPath(import.meta.url));
const preCommit = path.join(hooksDir, "pre-commit.mjs");
const commitMsg = path.join(hooksDir, "commit-msg.mjs");
const tempRoots = [];

function tempRoot() {
  const dir = mkdtempSync(path.join(os.tmpdir(), "flowdesk-hooks-"));
  tempRoots.push(dir);
  return dir;
}

function createRepo() {
  const root = tempRoot();
  const git = (...args) =>
    execFileSync("git", args, {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "Hook Fixture");
  git("config", "user.email", "fixture@example.invalid");
  git("config", "commit.gpgsign", "false");
  git("config", "core.hooksPath", ".unused-hooks");
  writeFileSync(path.join(root, "version"), "3.8.0\n");
  writeFileSync(path.join(root, "RELEASE.md"), "# FlowDesk v3.8.0\n");
  mkdirSync(path.join(root, "frontend"), { recursive: true });
  writeFileSync(path.join(root, "frontend", "App.tsx"), "export const a = 1;\n");
  git("add", ".");
  git("commit", "-qm", "chore: initial fixture");
  return { root, git };
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("commit-msg hook", () => {
  it("accepts valid messages and rejects invalid ones from a file", () => {
    const root = tempRoot();
    const messageFile = path.join(root, "COMMIT_EDITMSG");
    writeFileSync(messageFile, "feat(todos): add Markdown export\n");
    expect(
      spawnSync(process.execPath, [commitMsg, messageFile], { encoding: "utf8" })
        .status,
    ).toBe(0);

    writeFileSync(messageFile, "feat: Add export\n");
    const rejected = spawnSync(process.execPath, [commitMsg, messageFile], {
      encoding: "utf8",
    });
    expect(rejected.status).toBe(1);
    expect(rejected.stderr).toContain("commit-msg gate");
    expect(rejected.stderr).toContain("lowercase imperative");
  });

  it("lints a revision range for CI", () => {
    const { root, git } = createRepo();
    const base = git("rev-parse", "HEAD");
    writeFileSync(path.join(root, "a.txt"), "a\n");
    git("add", "a.txt");
    git("commit", "-qm", "feat(ui): add a valid change");
    const valid = spawnSync(
      process.execPath,
      [commitMsg, "--range", `${base}..HEAD`],
      { cwd: root, encoding: "utf8" },
    );
    expect(valid.status, valid.stdout + valid.stderr).toBe(0);

    writeFileSync(path.join(root, "b.txt"), "b\n");
    git("add", "b.txt");
    git("commit", "-qm", "Bad message without type");
    const invalid = spawnSync(
      process.execPath,
      [commitMsg, "--range", `${base}..HEAD`],
      { cwd: root, encoding: "utf8" },
    );
    expect(invalid.status).toBe(1);
    expect(invalid.stderr).toContain("Bad message without type");
  }, 30000);
});

describe("pre-commit gate", () => {
  it("rejects a version bump staged with non-release files and accepts pure release files", () => {
    const { root, git } = createRepo();
    writeFileSync(path.join(root, "version"), "3.9.0\n");
    writeFileSync(path.join(root, "app.txt"), "code\n");
    git("add", "version", "app.txt");
    const rejected = spawnSync(process.execPath, [preCommit], {
      cwd: root,
      encoding: "utf8",
    });
    expect(rejected.status).toBe(1);
    expect(rejected.stdout).toContain("release commit");
    expect(rejected.stdout).toContain("app.txt");

    git("reset", "-q", "HEAD", "app.txt");
    git("add", "RELEASE.md", "version");
    writeFileSync(path.join(root, "RELEASE.md"), "# FlowDesk v3.9.0\n");
    git("add", "RELEASE.md");
    const accepted = spawnSync(process.execPath, [preCommit], {
      cwd: root,
      encoding: "utf8",
    });
    expect(accepted.status, accepted.stdout + accepted.stderr).toBe(0);
    expect(accepted.stdout).toContain("only release files staged");
  }, 30000);

  it("reminds on source edits and blocks new source files without docs", () => {
    const { root, git } = createRepo();
    writeFileSync(path.join(root, "frontend", "App.tsx"), "export const a = 2;\n");
    git("add", "frontend/App.tsx");
    const reminder = spawnSync(process.execPath, [preCommit], {
      cwd: root,
      encoding: "utf8",
    });
    expect(reminder.status, reminder.stdout + reminder.stderr).toBe(0);
    expect(reminder.stdout).toContain("documentation currency");

    git("reset", "-q");
    writeFileSync(
      path.join(root, "frontend", "NewPanel.tsx"),
      "export const Panel = () => null;\n",
    );
    git("add", "frontend/NewPanel.tsx");
    const blocked = spawnSync(process.execPath, [preCommit], {
      cwd: root,
      encoding: "utf8",
    });
    expect(blocked.status).toBe(1);
    expect(blocked.stdout).toContain("new or removed source files");

    const waived = spawnSync(process.execPath, [preCommit], {
      cwd: root,
      encoding: "utf8",
      env: { ...process.env, FLOWDESK_DOC_GATE: "none" },
    });
    expect(waived.status, waived.stdout + waived.stderr).toBe(0);
    expect(waived.stdout).toContain("FLOWDESK_DOC_GATE=none");
  }, 30000);
});

describe("install-git-hooks", () => {
  it("sets core.hooksPath to .githooks and is idempotent", () => {
    const { root, git } = createRepo();
    mkdirSync(path.join(root, ".githooks"));
    const first = installGitHooks(root, { env: {} });
    expect(first.installed).toBe(true);
    expect(first.already).toBe(false);
    expect(git("config", "--get", "core.hooksPath")).toBe(".githooks");
    const second = installGitHooks(root, { env: {} });
    expect(second.installed).toBe(true);
    expect(second.already).toBe(true);
    expect(installGitHooks(root, { env: { CI: "true" } }).installed).toBe(false);
  });
});
