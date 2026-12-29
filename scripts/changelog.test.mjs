import { afterEach, describe, expect, it } from "vitest";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import {
  classifyCommit,
  parseConventionalSubject,
  renderDigest,
} from "./changelog.mjs";

const script = fileURLToPath(new URL("./changelog.mjs", import.meta.url));
const tempRoots = [];

function createRepo() {
  const root = mkdtempSync(path.join(os.tmpdir(), "flowdesk-changelog-"));
  tempRoots.push(root);
  const git = (...args) =>
    execFileSync("git", args, {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "Changelog Fixture");
  git("config", "user.email", "fixture@example.invalid");
  git("config", "commit.gpgsign", "false");
  git("config", "core.hooksPath", ".unused-hooks");
  const commit = (subject, file, content = subject) => {
    writeFileSync(path.join(root, file), content + "\n");
    git("add", file);
    git("commit", "-qm", subject);
    return git("rev-parse", "HEAD");
  };
  commit("chore: initial fixture", "base.txt");
  git("tag", "-a", "v1.0.0", "-m", "Release v1.0.0");
  return { root, git, commit };
}

afterEach(() => {
  for (const dir of tempRoots.splice(0)) {
    rmSync(dir, { recursive: true, force: true });
  }
});

describe("changelog digest helpers", () => {
  it("parses conventional subjects and classifies skips", () => {
    expect(parseConventionalSubject("feat(network)!: add export")).toEqual({
      type: "feat",
      scope: "network",
      breaking: true,
      summary: "add export",
    });
    expect(parseConventionalSubject("plain subject")).toBeNull();
    expect(
      classifyCommit({ subject: "Merge branch 'main'" }).include,
    ).toBe(false);
    expect(
      classifyCommit({ subject: "chore(release): bump version to 1.1.0" }).reason,
    ).toBe("release bump");
    expect(classifyCommit({ subject: "test(ui): add case" }).include).toBe(false);
    expect(
      classifyCommit({ subject: "fix(ui): align cards" }).include,
    ).toBe(true);
    expect(
      classifyCommit(
        { subject: "feat(api): remove v1", body: "BREAKING CHANGE: gone" },
        { all: true },
      ).breaking,
    ).toBe(true);
  });

  it("renders grouped bullets with canonical commit links", () => {
    const sha = "abcdef1234567890abcdef1234567890abcdef12";
    const digest = renderDigest(
      [
        { hash: sha, subject: "feat(network)!: add | export", body: "" },
        { hash: "11111111", subject: "fix(ui): align cards", body: "" },
        { hash: "22222222", subject: "test(ui): add case", body: "" },
        { hash: "33333333", subject: "chore(release): bump version to 1.1.0", body: "" },
      ],
      { from: "v1.0.0", to: "HEAD" },
    );
    expect(digest.text).toContain("## 破坏性变更");
    expect(digest.text).toContain("## 新功能 (feat)");
    expect(digest.text).toContain("## 修复 (fix)");
    expect(digest.text).not.toContain("release bump");
    expect(digest.text).toContain(
      "- **network** — add \\| export | [`abcdef12`](https://github.com/muutot/FlowDesk/commit/abcdef12)",
    );
    expect(digest.included).toHaveLength(2);
    expect(digest.skipped.map((c) => c.hash)).toContain("22222222");
  });
});

describe("changelog CLI", () => {
  it("prints a digest for the latest tag range", () => {
    const { root, commit } = createRepo();
    commit("feat(network): add traffic export", "a.txt");
    commit("fix(ui): align cards", "b.txt");
    commit("test(ui): add case", "c.txt");
    const result = spawnSync(process.execPath, [script], {
      cwd: root,
      encoding: "utf8",
    });
    expect(result.status, result.stderr).toBe(0);
    expect(result.stdout).toContain("## 新功能 (feat)");
    expect(result.stdout).toContain("add traffic export");
    expect(result.stdout).toContain("## 修复 (fix)");
    expect(result.stdout).not.toContain("add case");
    expect(result.stdout).toMatch(/\[`[0-9a-f]{8}`\]\(https:\/\/github\.com\/muutot\/FlowDesk\/commit\/[0-9a-f]{8}\)/);
  }, 30000);

  it("supports --all and explicit ranges, and rejects bad revisions", () => {
    const { root, commit, git } = createRepo();
    const base = git("rev-parse", "HEAD");
    commit("feat(api): add endpoint", "a.txt");
    commit("refactor(frontend): split module", "b.txt");
    commit("test(ui): add case", "c.txt");
    const result = spawnSync(
      process.execPath,
      [script, "--from", base, "--to", "HEAD", "--all"],
      { cwd: root, encoding: "utf8" },
    );
    expect(result.status, result.stderr).toBe(0);
    expect(result.stdout).toContain("## 重构 (refactor)");
    expect(result.stdout).toContain("## 其它");
    expect(result.stdout).toContain("add case");

    const empty = spawnSync(
      process.execPath,
      [script, "--from", "HEAD", "--to", "HEAD"],
      { cwd: root, encoding: "utf8" },
    );
    expect(empty.status, empty.stderr).toBe(0);
    expect(empty.stdout).toContain("没有可列出的常规提交");

    const bad = spawnSync(
      process.execPath,
      [script, "--from", "does-not-exist", "--to", "HEAD"],
      { cwd: root, encoding: "utf8" },
    );
    expect(bad.status).toBe(1);
    expect(bad.stderr).toContain("cannot read git range");
  }, 30000);
});
